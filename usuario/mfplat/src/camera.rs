//! The cameras: which ones there are, and a source for each one. Their images come from `usb_camera.sys`,
//! which is not in the image of windrost: it is downloaded when there is a camera.

use crate::attributes::{Store, Value, join};
use crate::common::*;
use crate::events::{Events, Payload};
use crate::source::{self, streams_of};
use crate::{attributes, buffers, has_attributes, has_events, types, work};
use shared::{Format, Image};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;

#[path = "../../../drivers/usb_camera/src/shared.rs"]
mod shared;

/// `KSCATEGORY_VIDEO_CAMERA`.
const CAMERAS: GUID = GUID::from_u128(0xe5323777_f976_4f5b_9b55_b94699c46e44);

// --- Which ones there are ---

/// `DEVPROPKEY`.
#[repr(C)]
struct Key(GUID, u32);

/// What the device says that it is called, and what windrost calls it.
const OWN_NAME: Key = Key(GUID::from_u128(0x540b947e_8b40_45bc_a8a2_6a0b894cbda2), 4);
const NAME: Key = Key(GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), 10);
const ID: Key = Key(GUID::from_u128(0x78c34fc8_104a_4aca_9ea4_524d52996e57), 256);

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        size: *mut u32,
        class: *const GUID,
        device: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const GUID,
        device: *const u16,
        target: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_PropertyW(
        path: *const u16,
        key: *const Key,
        kind: *mut u32,
        target: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> u32;
    fn CM_Locate_DevNodeW(device: *mut u32, name: *const u16, flags: u32) -> u32;
    fn CM_Get_DevNode_PropertyW(
        device: u32,
        key: *const Key,
        kind: *mut u32,
        target: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn until_null(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// Their paths, as `CreateFile` wants them.
fn paths() -> Vec<String> {
    let none = std::ptr::null();
    let mut size = 0;
    // SAFETY: the size is that of the buffer.
    let list = unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut size, &CAMERAS, none, 0) != 0 {
            return Vec::new();
        }
        let mut list = vec![0u16; size as usize];
        if CM_Get_Device_Interface_ListW(&CAMERAS, none, list.as_mut_ptr(), size, 0) != 0 {
            return Vec::new();
        }
        list
    };
    let all = list.split(|unit| *unit == 0);
    all.filter(|one| !one.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// A text of something that has properties.
fn text_with(read: impl Fn(*mut u32, *mut u8, *mut u32) -> u32) -> Option<String> {
    const ROOM: usize = 512;
    let mut room = [0u16; ROOM];
    let (mut kind, mut size) = (0, (ROOM * 2) as u32);
    let code = read(&mut kind, room.as_mut_ptr().cast(), &mut size);
    Some(until_null(&room)).filter(|text| code == 0 && !text.is_empty())
}

fn name_of(path: &str) -> String {
    let path = wide(path);
    // SAFETY: the texts end in a null, and the sizes are those of the buffers.
    let id = text_with(|kind, target, size| unsafe {
        CM_Get_Device_Interface_PropertyW(path.as_ptr(), &ID, kind, target, size, 0)
    });
    let own = |key: &Key| {
        let id = wide(id.as_ref()?);
        let mut device = 0;
        // SAFETY: the same.
        unsafe {
            if CM_Locate_DevNodeW(&mut device, id.as_ptr(), 0) != 0 {
                return None;
            }
            text_with(|kind, target, size| {
                CM_Get_DevNode_PropertyW(device, key, kind, target, size, 0)
            })
        }
    };
    own(&OWN_NAME)
        .or_else(|| own(&NAME))
        .unwrap_or_else(|| "USB Camera".into())
}

/// What a program reads of one before opening it.
fn describe(path: &str) -> Store {
    let text = |text: &str| Value::Text(text.encode_utf16().collect());
    let store = Store::default();
    store.set(
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
        Value::Guid(MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID),
    );
    store.set(MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, text(&name_of(path)));
    store.set(
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
        text(path),
    );
    store.set(
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_CATEGORY,
        Value::Guid(CAMERAS),
    );
    store.set(
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_HW_SOURCE,
        Value::U32(1),
    );
    store
}

// --- The source ---

/// The tables that a JPEG can do without, because they are always the same (ITU-T T.81, K.3): many cameras
/// do not send them.
fn with_tables(data: &[u8]) -> Option<Vec<u8>> {
    const TABLES: u8 = 0xC4;
    const PIXELS: u8 = 0xDA;
    const LENGTHS: [[u8; 16]; 4] = [
        [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
        [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D],
        [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
        [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
    ];
    /// The first ones of each table, up to where they go on in order.
    const BRIGHTNESS: &[u8] = &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52,
        0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2A,
    ];
    const COLOR: &[u8] = &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33,
        0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18,
        0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A,
    ];
    let mut at = 2;
    loop {
        let [0xFF, kind, high, low] = *data.get(at..at + 4)?.as_array()? else {
            return None;
        };
        match kind {
            TABLES => return None,
            PIXELS => break,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])),
        }
    }
    // After those, each row from its first column, which is not the same in all of them.
    let rest = |first: u8, color: bool| {
        (3..=15u8).flat_map(move |row| {
            let start = match row {
                3 => first,
                4..=7 => 3,
                8 if color => 2,
                8 => 3,
                9..=13 => 2,
                _ => 1 + u8::from(color),
            };
            (start..=10).map(move |column| row << 4 | column)
        })
    };
    let simple: Vec<u8> = (0..12).collect();
    let sorted = |own: &[u8], first: u8, color: bool| -> Vec<u8> {
        own.iter().copied().chain(rest(first, color)).collect()
    };
    let values = [
        simple.clone(),
        sorted(BRIGHTNESS, 4, false),
        simple,
        sorted(COLOR, 5, true),
    ];
    let mut tables = Vec::new();
    for ((class, lengths), values) in [0x00, 0x10, 0x01, 0x11].iter().zip(LENGTHS).zip(&values) {
        let count: usize = lengths.iter().map(|one| usize::from(*one)).sum();
        debug_assert!(count == values.len());
        tables.extend([0xFF, TABLES]);
        tables.extend((19 + count as u16).to_be_bytes());
        tables.push(*class);
        tables.extend(lengths);
        tables.extend(values.iter().take(count));
    }
    Some([&data[..at], &tables, &data[at..]].concat())
}

/// How it ends, and how much it gives.
fn ask(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    let mut count = 0;
    let output = (!output.is_empty()).then_some(output);
    // SAFETY: the sizes are those of the buffers.
    unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            code,
            (!input.is_empty()).then_some(input.as_ptr().cast()),
            input.len() as u32,
            output.as_ref().map(|room| room.as_ptr().cast_mut().cast()),
            output.as_ref().map_or(0, |room| room.len()) as u32,
            Some(&mut count),
            None,
        )?
    };
    Ok(count as usize)
}

fn formats(file: &File) -> Result<Vec<Format>> {
    const SIZE: usize = size_of::<Format>();
    let mut room = vec![0; SIZE * shared::FORMATS];
    let size = ask(file, shared::LIST, &[], &mut room)?;
    let all = room[..size].chunks_exact(SIZE);
    // SAFETY: they are four numbers.
    Ok(all
        .map(|one| unsafe { one.as_ptr().cast::<Format>().read_unaligned() })
        .collect())
}

fn to_type(format: &Format) -> IMFMediaType {
    let (width, height) = (format.width as usize, format.height as usize);
    // 30 in each second, and not 30.00003.
    let rate = match SECOND as u32 % format.interval {
        0 => [SECOND as u32 / format.interval, 1],
        _ => {
            let whole = (SECOND as f64 / format.interval as f64).round();
            let is_near = (SECOND as f64 / whole - format.interval as f64).abs() < 1.0;
            match is_near {
                true => [whole as u32, 1],
                false => [SECOND as u32, format.interval],
            }
        }
    };
    let guid = format_guid(format.kind);
    if let Some(kind) = crate::pixels::Format::from_guid(&guid) {
        let image = types::Image {
            format: kind,
            width,
            height,
            rate,
            stride: None,
            rotation: 0,
            colors: Default::default(),
        };
        return image.to_type();
    }
    types::from_list(&[
        (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
        (MF_MT_SUBTYPE, Value::Guid(guid)),
        (MF_MT_FRAME_SIZE, join([format.width, format.height])),
        (MF_MT_FRAME_RATE, join(rate)),
        (MF_MT_PIXEL_ASPECT_RATIO, join([1, 1])),
        (
            MF_MT_INTERLACE_MODE,
            Value::U32(MFVideoInterlace_Progressive.0 as u32),
        ),
        (MF_MT_ALL_SAMPLES_INDEPENDENT, Value::U32(1)),
    ])
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Stopped,
    Paused,
    Playing,
    Over,
}

struct State {
    phase: Phase,
    /// The format that the camera is sending, and how many times it has been started.
    running: Option<usize>,
    turn: u32,
    is_known: bool,
    requests: VecDeque<Option<Free<IUnknown>>>,
}

/// What the source, its stream and the one who reads have in common.
struct Core {
    file: File,
    formats: Vec<Format>,
    state: Mutex<State>,
    events: Events,
}

// SAFETY: what there is in its events can go from one thread to another, as everything of Media Foundation.
unsafe impl Send for Core {}
// SAFETY: the same.
unsafe impl Sync for Core {}

impl Core {
    /// The camera sends images of that format, and somebody reads them.
    fn run(self: &Arc<Self>, which: usize) -> Result<()> {
        let mut state = lock(&self.state);
        if state.running == Some(which) {
            return Ok(());
        }
        self.rest(&mut state);
        ask(
            &self.file,
            shared::START,
            &(which as u32).to_le_bytes(),
            &mut [],
        )
        .map_err(|_| {
            // Almost always, another program has it.
            Error::from_hresult(MF_E_HW_MFT_FAILED_START_STREAMING)
        })?;
        state.running = Some(which);
        let (own, turn) = (self.clone(), state.turn);
        work::thread("camera", move || own.read(turn, which));
        Ok(())
    }

    fn rest(&self, state: &mut State) {
        state.turn += 1;
        if state.running.take().is_some() {
            let _ = ask(&self.file, shared::STOP, &[], &mut []);
        }
    }

    fn read(&self, turn: u32, which: usize) {
        const HEAD: usize = size_of::<Image>();
        /// Nothing in a second: some take a while to start.
        const NOT_YET: HRESULT = HRESULT(0x8007_0079_u32 as i32);
        let format = &self.formats[which];
        let duration = format.interval as i64;
        let most = (format.width * format.height * 4) as usize;
        let mut room = vec![0; HEAD + most.max(1 << 16)];
        loop {
            let result = ask(&self.file, shared::NEXT, &[], &mut room);
            let time = system_time();
            let request = {
                let mut state = lock(&self.state);
                if state.turn != turn {
                    return;
                }
                match &result {
                    Ok(_) if state.phase == Phase::Playing => state.requests.pop_front(),
                    Ok(_) => None,
                    Err(error) if error.code() == NOT_YET => continue,
                    Err(_) => {
                        state.running = None;
                        drop(state);
                        // It has been unplugged.
                        let status = MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED;
                        return self.events.send_error(MEError, status);
                    }
                }
            };
            // Those that nobody has asked for are lost: whoever uses a camera wants what it sees now.
            let (Some(request), Ok(size)) = (request, result) else {
                continue;
            };
            let data = &room[HEAD..size.max(HEAD)];
            let whole = match format.kind {
                shared::MJPG => with_tables(data),
                _ => None,
            };
            let sample = buffers::filled(whole.as_deref().unwrap_or(data))
                .and_then(|buffer| buffers::sample_with(&buffer, time, duration));
            match sample {
                Ok(sample) => {
                    // SAFETY: calls to our object.
                    unsafe {
                        let _ = sample.SetUINT32(&MFSampleExtension_CleanPoint, 1);
                        if let Some(Free(request)) = request {
                            let _ = sample.SetUnknown(&MFSampleExtension_Token, &request);
                        }
                    }
                    self.events.send(MEMediaSample, Payload::object(&sample));
                }
                Err(error) => self.events.send_error(MEError, error.code()),
            }
        }
    }
}

#[implement(IMFMediaSourceEx, IMFGetService)]
struct Source {
    core: Arc<Core>,
    events: Events,
    presentation: IMFPresentationDescriptor,
    stream: Mutex<Option<IMFMediaStream>>,
    attributes: IMFAttributes,
}

#[implement(IMFMediaStream)]
struct Stream {
    core: Arc<Core>,
    /// Until it closes.
    source: Mutex<Option<IMFMediaSource>>,
    descriptor: IMFStreamDescriptor,
}

has_events! { Source_Impl }

impl Drop for Source {
    fn drop(&mut self) {
        let mut state = lock(&self.core.state);
        state.phase = Phase::Over;
        self.core.rest(&mut state);
    }
}

fn open(path: &str, about: Store) -> Result<IMFMediaSource> {
    let file = OpenOptions::new().read(true).write(true).open(path);
    let file = file.map_err(|error| {
        let code = error.raw_os_error().unwrap_or(2) as u32;
        Error::from_hresult(HRESULT::from_win32(code))
    })?;
    let formats = formats(&file)?;
    if formats.is_empty() {
        return fail(MF_E_INVALIDMEDIATYPE);
    }
    let kinds = formats.iter().map(to_type).collect();
    let descriptor = source::stream_descriptor(0, kinds);
    let about_stream: IMFAttributes = descriptor.cast()?;
    // SAFETY: calls to our object.
    unsafe {
        about_stream.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        about_stream.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
    }
    let core = Arc::new(Core {
        file,
        formats,
        state: Mutex::new(State {
            phase: Phase::Stopped,
            running: None,
            turn: 0,
            is_known: false,
            requests: VecDeque::new(),
        }),
        events: Events::default(),
    });
    let attributes = attributes::new();
    about.copy_to(&attributes)?;
    let source: IMFMediaSourceEx = Source {
        core: core.clone(),
        events: Events::default(),
        presentation: source::presentation(vec![descriptor.clone()]),
        stream: Mutex::default(),
        attributes,
    }
    .into();
    let own: IMFMediaSource = source.cast()?;
    let stream = Stream {
        core,
        source: Mutex::new(Some(own.clone())),
        descriptor,
    };
    *lock(&source.cast_object_ref::<Source>()?.stream) = Some(stream.into());
    Ok(own)
}

/// `PINNAME_VIDEO_CAPTURE`: what it sees, and not photos.
const PINNAME_VIDEO_CAPTURE: GUID = GUID::from_u128(0xfb6c4281_0353_11d1_905f_0000c0cc16ba);

impl Source {
    fn phase(&self) -> Result<Phase> {
        match lock(&self.core.state).phase {
            Phase::Over => fail(MF_E_SHUTDOWN),
            phase => Ok(phase),
        }
    }

    fn stream(&self) -> Result<IMFMediaStream> {
        lock(&self.stream)
            .clone()
            .ok_or(Error::from_hresult(MF_E_SHUTDOWN))
    }

    /// Which one of its formats is the one of a type.
    fn find(&self, kind: &IMFMediaType) -> Result<usize> {
        let mut all = self.core.formats.iter().map(to_type);
        let rate = attributes::pair(kind, &MF_MT_FRAME_RATE);
        let same = |own: &IMFMediaType| types::fits(own, kind);
        let exact = |own: &IMFMediaType| {
            same(own) && (rate.is_none() || rate == attributes::pair(own, &MF_MT_FRAME_RATE))
        };
        let found = all.position(|own| exact(&own));
        let found = found.or_else(|| {
            let mut all = self.core.formats.iter().map(to_type);
            all.position(|own| same(&own))
        });
        found.ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.phase()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }
    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.phase()?;
        // SAFETY: a call to our object.
        unsafe { self.presentation.Clone() }
    }
    fn Start(
        &self,
        wanted: Ref<IMFPresentationDescriptor>,
        format: *const GUID,
        position: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            let is_time = format.as_ref().is_none_or(|id| *id == GUID::zeroed());
            if !is_time {
                return fail(MF_E_UNSUPPORTED_TIME_FORMAT);
            }
            let position = Variant::read(position);
            // There is nothing but now.
            if position.as_time().is_some_and(|time| time != 0) {
                return fail(MF_E_INVALIDREQUEST);
            }
        }
        self.phase()?;
        let wanted = streams_of(wanted.ok()?)?;
        let chosen = wanted.iter().find(|one| one.1);
        let stream = self.stream()?;
        let was_known = match chosen {
            Some((descriptor, _)) => {
                let which = self.find(&source::type_of(descriptor)?)?;
                self.core.run(which)?;
                let mut state = lock(&self.core.state);
                state.phase = Phase::Playing;
                std::mem::replace(&mut state.is_known, true)
            }
            None => {
                let mut state = lock(&self.core.state);
                self.core.rest(&mut state);
                state.phase = Phase::Playing;
                false
            }
        };
        let time = || Payload::time(system_time());
        if chosen.is_some() {
            let kind = if was_known {
                MEUpdatedStream
            } else {
                MENewStream
            };
            self.events.send(kind, Payload::object(&stream));
            self.core.events.send(MEStreamStarted, time());
        }
        self.events.send(MESourceStarted, time());
        Ok(())
    }
    fn Stop(&self) -> Result<()> {
        self.phase()?;
        let was_running = {
            let mut state = lock(&self.core.state);
            state.phase = Phase::Stopped;
            state.requests.clear();
            let was_running = state.running.is_some();
            self.core.rest(&mut state);
            was_running
        };
        if was_running {
            self.core.events.send(MEStreamStopped, Payload::Nothing);
        }
        self.events.send(MESourceStopped, Payload::Nothing);
        Ok(())
    }
    fn Pause(&self) -> Result<()> {
        if self.phase()? != Phase::Playing {
            return fail(MF_E_INVALID_STATE_TRANSITION);
        }
        lock(&self.core.state).phase = Phase::Paused;
        self.core.events.send(MEStreamPaused, Payload::Nothing);
        self.events.send(MESourcePaused, Payload::Nothing);
        Ok(())
    }
    fn Shutdown(&self) -> Result<()> {
        self.phase()?;
        {
            let mut state = lock(&self.core.state);
            state.phase = Phase::Over;
            state.requests.clear();
            self.core.rest(&mut state);
        }
        self.core.events.close();
        self.events.close();
        let stream = lock(&self.stream).take();
        if let Some(stream) = stream {
            let source = lock(&stream.cast_object_ref::<Stream>()?.source).take();
            drop(source);
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.phase()?;
        Ok(self.attributes.clone())
    }
    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        if id != 0 {
            return fail(MF_E_INVALIDSTREAMNUMBER);
        }
        // SAFETY: a call to our object.
        unsafe { self.stream()?.GetStreamDescriptor()?.cast() }
    }
    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _: *const GUID, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        fail(MF_E_UNSUPPORTED_SERVICE)
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        lock(&self.source)
            .clone()
            .ok_or(Error::from_hresult(MF_E_SHUTDOWN))
    }
    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        Ok(self.descriptor.clone())
    }
    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        let mut state = lock(&self.core.state);
        match state.phase {
            Phase::Over => fail(MF_E_SHUTDOWN),
            Phase::Stopped => fail(MF_E_INVALIDREQUEST),
            _ if state.running.is_none() => fail(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED),
            _ => {
                state.requests.push_back(token.cloned().map(Free));
                Ok(())
            }
        }
    }
}

impl IMFMediaEventGenerator_Impl for Stream_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        self.core.events.get(flags.0 & 1 != 0)
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.core.events.begin(callback, state)
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        self.core.events.end(result)
    }
    fn QueueEvent(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe { self.core.events.raw_put(kind, extended, status, value) }
    }
}

// --- Whoever opens them ---

/// One of those of the list: it is only opened when it is going to be used.
#[implement(IMFActivate)]
struct Found {
    store: Store,
    path: String,
    source: Mutex<Option<IMFMediaSource>>,
}

has_attributes! { Found_Impl }

impl IMFActivate_Impl for Found_Impl {
    fn ActivateObject(&self, id: *const GUID, target: *mut *mut c_void) -> Result<()> {
        let mut own = lock(&self.source);
        // One that has been closed is opened again.
        // SAFETY: calls to our object, and the caller guarantees the pointers.
        unsafe {
            if own
                .as_ref()
                .is_some_and(|one| one.GetCharacteristics().is_err())
            {
                *own = None;
            }
            if own.is_none() {
                *own = Some(open(&self.path, self.store.copy())?);
            }
            match &*own {
                Some(source) => give_as(target, source, id),
                None => fail(E_UNEXPECTED),
            }
        }
    }
    fn ShutdownObject(&self) -> Result<()> {
        if let Some(source) = lock(&self.source).take() {
            // SAFETY: a call to our object.
            let _ = unsafe { source.Shutdown() };
        }
        Ok(())
    }
    fn DetachObject(&self) -> Result<()> {
        *lock(&self.source) = None;
        Ok(())
    }
}

fn found(path: String) -> IMFActivate {
    Found {
        store: describe(&path),
        path,
        source: Mutex::default(),
    }
    .into()
}

/// What is asked for: cameras or microphones.
unsafe fn is_for_cameras(list: *mut c_void) -> Result<bool> {
    // SAFETY: the caller guarantees it.
    let list = unsafe { IMFAttributes::from_raw_borrowed(&list) };
    let list = list.ok_or(Error::from_hresult(E_INVALIDARG))?;
    match attributes::id(list, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE) {
        Some(MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID) => Ok(true),
        Some(_) => Ok(false),
        None => fail(MF_E_ATTRIBUTENOTFOUND),
    }
}

/// The one that the program has chosen, by its path.
unsafe fn chosen(list: *mut c_void) -> Result<String> {
    // SAFETY: the same.
    unsafe {
        if !is_for_cameras(list)? {
            return fail(E_NOTIMPL);
        }
        let list = IMFAttributes::from_raw_borrowed(&list);
        let list = list.ok_or(Error::from_hresult(E_INVALIDARG))?;
        let key = &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK;
        let mut room = vec![0; list.GetStringLength(key)? as usize + 1];
        list.GetString(key, &mut room, None)?;
        Ok(until_null(&room))
    }
}

/// The cameras that there are. Microphones are only seen through WASAPI.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFEnumDeviceSources(
    list: *mut c_void,
    target: *mut *mut c_void,
    count: *mut u32,
) -> HRESULT {
    guard(|| unsafe {
        if target.is_null() || count.is_null() {
            return fail(E_POINTER);
        }
        put(target, std::ptr::null_mut());
        put(count, 0);
        let all = match is_for_cameras(list)? {
            true => paths(),
            false => Vec::new(),
        };
        if all.is_empty() {
            return Ok(());
        }
        let all: Vec<*mut c_void> = all.into_iter().map(|one| found(one).into_raw()).collect();
        put(target, allocate(&all)?.cast());
        put(count, all.len() as u32);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDeviceSource(
    list: *mut c_void,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        put(target, std::ptr::null_mut());
        let path = chosen(list)?;
        give(target, open(&path, describe(&path))?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDeviceSourceActivate(
    list: *mut c_void,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        put(target, std::ptr::null_mut());
        give(target, found(chosen(list)?))
    })
}
