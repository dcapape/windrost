//! The sound output: the speakers, which also set the pace of everything else.

use crate::attributes::Value;
use crate::audio::Mixer;
use crate::buffers;
use crate::clock::Phase;
use crate::common::*;
use crate::play::{Output, Turn};
use crate::types::{self, Sound};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

/// How loud it is, for the output and for the one who changes it.
pub struct Volume {
    state: Mutex<Levels>,
}

#[derive(Clone, PartialEq)]
pub struct Levels {
    pub master: f32,
    pub is_mute: bool,
    pub channels: Vec<f32>,
}

impl Volume {
    pub fn new() -> Arc<Self> {
        let channels = vec![1.0; 2];
        Arc::new(Self {
            state: Mutex::new(Levels {
                master: 1.0,
                is_mute: false,
                channels,
            }),
        })
    }

    pub fn get(&self) -> Levels {
        lock(&self.state).clone()
    }

    pub fn change<T>(&self, work: impl FnOnce(&mut Levels) -> T) -> T {
        work(&mut lock(&self.state))
    }
}

struct Device {
    client: IAudioClient,
    render: IAudioRenderClient,
    volume: Option<IAudioStreamVolume>,
    /// Samples that fit in all.
    room: u32,
    is_running: bool,
}

pub struct Speakers {
    volume: Arc<Volume>,
    kind: Option<Sound>,
    /// Without one, it is as if it was heard.
    device: Option<Device>,
    /// What is applied now.
    levels: Option<Levels>,
    mixer: Option<(f64, Mixer)>,
    /// What does not fit yet, and until when what has been written gets.
    pending: Vec<f32>,
    end: Option<i64>,
}

// SAFETY: the objects of WASAPI can be used from any thread.
unsafe impl Send for Speakers {}

/// What the output keeps ahead: enough for the images not to leave it without anything.
const AHEAD: i64 = SECOND * 3 / 10;
/// A silence shorter than this is only a rounding of the times.
const SHORTEST: i64 = SECOND / 50;

impl Speakers {
    pub fn new(volume: Arc<Volume>) -> Self {
        Self {
            volume,
            kind: None,
            device: None,
            levels: None,
            mixer: None,
            pending: Vec::new(),
            end: None,
        }
    }

    /// Prepares the default output. If there is none, nothing is heard.
    fn open(kind: &Sound) -> Result<Device> {
        const FLOAT: u16 = 3;
        let block = (kind.channels * 4) as u16;
        let format = WAVEFORMATEX {
            wFormatTag: FLOAT,
            nChannels: kind.channels as u16,
            nSamplesPerSec: kind.rate,
            nAvgBytesPerSec: kind.rate * block as u32,
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: calls to objects of the system.
        unsafe {
            let list: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = list.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let flags =
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, AHEAD, 0, &format, None)?;
            Ok(Device {
                render: client.GetService()?,
                volume: client.GetService().ok(),
                room: client.GetBufferSize()?,
                client,
                is_running: false,
            })
        }
    }

    /// The volume, if it has changed.
    fn apply(&mut self) {
        let levels = self.volume.get();
        if self.levels.as_ref() == Some(&levels) {
            return;
        }
        if let Some(volume) = self
            .device
            .as_ref()
            .and_then(|device| device.volume.as_ref())
        {
            let master = if levels.is_mute { 0.0 } else { levels.master };
            // SAFETY: the same.
            unsafe {
                let count = volume.GetChannelCount().unwrap_or(0) as usize;
                let level = |index| levels.channels.get(index).copied().unwrap_or(1.0);
                let all: Vec<f32> = (0..count).map(|index| level(index) * master).collect();
                let _ = volume.SetAllVolumes(&all);
            }
        }
        self.levels = Some(levels);
    }

    /// Starts or stops with the clock, and writes what fits. `false` if it is all written.
    fn advance(&mut self, turn: &Turn) -> Result<bool> {
        let Some(kind) = self.kind else {
            return Ok(false);
        };
        self.apply();
        let is_playing = turn.clock.phase() == Phase::Playing;
        let speed = turn.clock.rate();
        let frame = kind.channels as usize;
        let end = self.end.unwrap_or(turn.start);
        let waiting = self.pending.len() / frame;
        let length = |frames: usize| (frames as f64 * speed) as i64 * SECOND / kind.rate as i64;
        let Some(device) = &mut self.device else {
            // The time that it would take.
            if is_playing && turn.clock.now() + AHEAD >= end - length(waiting) {
                self.pending.clear();
            }
            return Ok(!self.pending.is_empty());
        };
        // SAFETY: the same, and what is written fits in what was asked for.
        unsafe {
            let queued = device.client.GetCurrentPadding()?;
            let count = (device.room - queued).min(waiting as u32);
            if count > 0 {
                let target = device.render.GetBuffer(count)? as *mut f32;
                let length = count as usize * frame;
                target.copy_from_nonoverlapping(self.pending.as_ptr(), length);
                device.render.ReleaseBuffer(count, 0)?;
                self.pending.drain(..length);
            }
            if is_playing != device.is_running {
                // Not before there is something: it would run out at once.
                if is_playing {
                    device.client.Start()?;
                } else {
                    device.client.Stop()?;
                }
                device.is_running = is_playing;
            } else if is_playing && queued > 0 {
                let ahead = length(waiting - count as usize) + length((queued + count) as usize);
                turn.clock.approach(end - ahead);
            }
        }
        Ok(!self.pending.is_empty())
    }

    /// Changes the speed, which also changes the tone.
    fn adapt(&mut self, samples: Vec<f32>, speed: f64) -> Vec<f32> {
        let Some(kind) = self.kind else {
            return samples;
        };
        if speed == 1.0 {
            self.mixer = None;
            return samples;
        }
        if self.mixer.as_ref().is_none_or(|mixer| mixer.0 != speed) {
            self.mixer = Some((speed, Mixer::new(kind, kind, speed)));
        }
        self.mixer
            .as_mut()
            .map_or(samples.clone(), |mixer| mixer.1.mix_floats(&samples))
    }
}

impl Output for Speakers {
    fn wanted(&self) -> Vec<IMFMediaType> {
        vec![types::from_list(&[
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Audio)),
            (MF_MT_SUBTYPE, Value::Guid(MFAudioFormat_Float)),
            (MF_MT_AUDIO_BITS_PER_SAMPLE, Value::U32(32)),
        ])]
    }

    fn set_type(&mut self, kind: &IMFMediaType) -> Result<()> {
        let kind = Sound::read(kind)?;
        if !kind.is_float || kind.bits != 32 {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        if self.kind != Some(kind) {
            self.forget();
            self.device = Self::open(&kind).ok();
            self.levels = None;
            self.mixer = None;
            self.kind = Some(kind);
            let count = kind.channels as usize;
            self.volume
                .change(|levels| levels.channels.resize(count, 1.0));
        }
        Ok(())
    }

    fn put(&mut self, sample: &IMFSample, turn: &Turn) -> Result<()> {
        let kind = self.kind.ok_or(Error::from_hresult(MF_E_NOT_INITIALIZED))?;
        let data = buffers::data_of(sample)?;
        let numbers = data.chunks_exact(4);
        let mut samples: Vec<f32> = numbers
            .map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]))
            .collect();
        let frame = kind.channels as usize;
        let frames_in =
            |time: i64| (time.max(0) as i128 * kind.rate as i128 / SECOND as i128) as usize;
        let time = buffers::time_of(sample);
        // From where it was asked for, not from where the piece started.
        let extra = frames_in(turn.start - time) * frame;
        samples.drain(..extra.min(samples.len()));
        let time = time.max(turn.start);
        let end = self.end.unwrap_or(turn.start);
        if time - end > SHORTEST {
            /// No more than this is written at once.
            const LONGEST: i64 = SECOND * 30;
            let silence = frames_in((time - end).min(LONGEST)) * frame;
            samples.splice(0..0, std::iter::repeat_n(0.0, silence));
            self.end = Some(time);
        }
        let length = samples.len() as i64;
        let end = self.end.unwrap_or(time);
        let own_end = time + (data.len() / 4 / frame) as i64 * SECOND / kind.rate as i64;
        self.end = Some(
            own_end
                .max(end)
                .min(end + length * SECOND / kind.rate as i64 + SHORTEST),
        );
        let samples = self.adapt(samples, turn.clock.rate());
        self.pending.extend(samples);
        while self.advance(turn)? && !turn.is_over() {
            turn.rest();
        }
        Ok(())
    }

    fn finish(&mut self, turn: &Turn) -> Result<()> {
        let end = self.end.unwrap_or(turn.start);
        while !turn.is_over() {
            let is_left = self.advance(turn)?;
            let queued = match &self.device {
                // SAFETY: the same.
                Some(device) => unsafe { device.client.GetCurrentPadding()? > 0 },
                None => turn.clock.now() < end,
            };
            if !is_left && !queued {
                break;
            }
            turn.rest();
        }
        if !turn.is_over() {
            // Those that still have something go on without it.
            if let Some(device) = &mut self.device
                && std::mem::take(&mut device.is_running)
            {
                // SAFETY: the same.
                let _ = unsafe { device.client.Stop() };
            }
        }
        Ok(())
    }

    fn forget(&mut self) {
        self.pending.clear();
        self.end = None;
        if let Some((_, mixer)) = &mut self.mixer {
            mixer.forget();
        }
        if let Some(device) = &mut self.device {
            device.is_running = false;
            // SAFETY: the same.
            unsafe {
                let _ = device.client.Stop();
                let _ = device.client.Reset();
            }
        }
    }
}
