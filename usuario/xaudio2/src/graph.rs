//! The voices and how the sound goes from one to another.

use crate::convert::{Frame, between, round};
use crate::effect::Chain;
use crate::filter::Filter;
use crate::matrix;
use crate::source::Source;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::nt::sound;

/// Passes per second.
pub const PASSES: u32 = 100;
/// Frames that each pass gives the kernel.
pub const FRAMES: usize = (sound::RATE / PASSES) as usize;

pub enum Kind {
    Source(Source),
    Submix,
    Master,
}

/// Where a voice sends its sound.
pub struct Output {
    pub to: u64,
    /// A row for each channel of the target.
    pub matrix: Vec<f32>,
    /// What it was really multiplied by at the end of the last pass.
    last: Vec<f32>,
    pub filter: Option<Filter>,
}

impl Output {
    pub fn new(to: u64, from: usize, channels: usize, has_filter: bool) -> Self {
        Self {
            to,
            matrix: matrix::usual(from, channels),
            last: Vec::new(),
            filter: has_filter.then(Filter::new),
        }
    }

    /// Adds the block to `target`. The volume changes little by little throughout the pass.
    fn add(&mut self, block: &[f32], target: &mut [f32], volumes: &[f32]) {
        let from = volumes.len();
        let channels = self.matrix.len() / from;
        let wanted = self.matrix.iter().zip(volumes.iter().cycle());
        let wanted: Vec<f32> = wanted.map(|(loud, volume)| loud * volume).collect();
        if self.last.len() != wanted.len() {
            self.last.clone_from(&wanted);
        }
        let count = (target.len() / channels) as f32;
        let mut filtered = Vec::new();
        let block = match &mut self.filter {
            Some(filter) => {
                filtered.extend_from_slice(block);
                filter.apply(&mut filtered, from);
                &filtered
            }
            None => block,
        };
        for (at, (&start, &end)) in self.last.iter().zip(&wanted).enumerate() {
            if start == 0.0 && end == 0.0 {
                continue;
            }
            let (source, channel) = (at % from, at / from);
            let step = (end - start) / count;
            let mut loud = start;
            let samples = block[source..].iter().step_by(from);
            for (total, sample) in target[channel..].iter_mut().step_by(channels).zip(samples) {
                loud += step;
                *total += sample * loud;
            }
        }
        self.last = wanted;
    }
}

/// From one rate to another, always the same ones, a pass at a time.
#[derive(Default)]
struct Stretch {
    /// The last three frames of the previous pass.
    before: Vec<f32>,
}

impl Stretch {
    fn apply(&mut self, block: &mut Vec<f32>, channels: usize, frames: usize) {
        let from = block.len() / channels;
        if from == frames {
            return;
        }
        self.before.resize(3 * channels, 0.0);
        self.before.extend_from_slice(block);
        let all = &self.before;
        block.clear();
        for frame in 0..frames {
            let (at, part) = (frame * from / frames, frame * from % frames);
            let part = part as f32 / frames as f32;
            block.extend((0..channels).map(|channel| {
                let around = [0, 1, 2, 3].map(|by| all[(at + by) * channels + channel]);
                between(around, part)
            }));
        }
        let rest = self.before.len() - 3 * channels;
        self.before.drain(..rest);
    }
}

pub struct Voice {
    pub kind: Kind,
    pub flags: u32,
    /// Those that come in, and those that come out of its effects.
    pub channels: usize,
    pub out_channels: usize,
    /// Of what comes in. For a source, that of the voices it goes to.
    pub rate: u32,
    pub stage: u32,
    /// The object that the program has.
    pub object: u64,
    pub volume: f32,
    pub channel_volumes: Vec<f32>,
    pub filter: Option<Filter>,
    pub chain: Chain,
    pub outputs: Vec<Output>,
    /// What it has to send in this pass, or what it has been sent.
    pub block: Vec<f32>,
    stretch: Stretch,
}

impl Voice {
    pub fn new(kind: Kind, flags: u32, channels: usize, rate: u32) -> Self {
        Self {
            kind,
            flags,
            channels,
            out_channels: channels,
            rate,
            stage: 0,
            object: 0,
            volume: 1.0,
            channel_volumes: alloc::vec![1.0; channels],
            filter: None,
            chain: Chain::default(),
            outputs: Vec::new(),
            block: Vec::new(),
            stretch: Stretch::default(),
        }
    }

    pub fn frames(&self) -> usize {
        (self.rate / PASSES) as usize
    }

    pub fn source(&mut self) -> Option<&mut Source> {
        match &mut self.kind {
            Kind::Source(source) => Some(source),
            _ => None,
        }
    }

    /// In which order they are processed: each one before those it goes to.
    fn order(&self) -> (u32, u32) {
        match self.kind {
            Kind::Source(_) => (0, 0),
            Kind::Submix => (1, self.stage),
            Kind::Master => (2, 0),
        }
    }

    /// Is there anything to be heard from it in this pass?
    fn is_active(&self) -> bool {
        match &self.kind {
            Kind::Source(source) => source.is_playing || source.has_tail,
            _ => true,
        }
    }
}

pub type Change = Box<dyn FnOnce(&mut Graph) + Send>;

#[derive(Default)]
pub struct Graph {
    pub voices: BTreeMap<u64, Voice>,
    pub master: Option<u64>,
    pub is_running: bool,
    pub callbacks: Vec<u64>,
    /// What has been left for `CommitChanges`, with its group.
    pub pending: Vec<(u32, Change)>,
    last: u64,
}

impl Graph {
    pub fn add(&mut self, voice: Voice) -> u64 {
        self.last += 1;
        self.voices.insert(self.last, voice);
        self.last
    }

    /// Makes the changes of a group, or all of them.
    pub fn commit(&mut self, group: Option<u32>) {
        let pending = core::mem::take(&mut self.pending);
        for (own, change) in pending {
            match group.is_none_or(|group| group == own) {
                true => change(self),
                false => self.pending.push((own, change)),
            }
        }
    }

    /// Takes the sound that the sources already have to the end, and turns it into frames.
    pub fn mix(&mut self, target: &mut Vec<Frame>) {
        let mut order: Vec<_> = self
            .voices
            .iter()
            .map(|(&id, voice)| (voice.order(), id))
            .collect();
        order.sort_unstable();
        target.clear();
        for (_, id) in order {
            // It is out while it is being processed, to be able to change the others.
            let Some(mut voice) = self.voices.remove(&id) else {
                continue;
            };
            if voice.is_active() {
                self.process(&mut voice, target);
            }
            voice.block.clear();
            self.voices.insert(id, voice);
        }
        target.resize(FRAMES, [0; 2]);
    }

    fn process(&mut self, voice: &mut Voice, target: &mut Vec<Frame>) {
        let frames = voice.frames();
        let mut block = core::mem::take(&mut voice.block);
        block.resize(frames * voice.channels, 0.0);
        if let Some(filter) = &mut voice.filter {
            filter.apply(&mut block, voice.channels);
        }
        voice.chain.process(&mut block, frames);
        let volumes = voice.channel_volumes.iter();
        let volumes: Vec<f32> = volumes.map(|volume| volume * voice.volume).collect();
        if matches!(voice.kind, Kind::Master) {
            voice.stretch.apply(&mut block, voice.out_channels, FRAMES);
            let mut sum = alloc::vec![0.0; FRAMES * 2];
            for output in &mut voice.outputs {
                output.add(&block, &mut sum, &volumes);
            }
            let sides = sum.as_chunks::<2>().0.iter();
            target.extend(sides.map(|frame| frame.map(round)));
            voice.block = block;
            return;
        }
        let rate = voice.outputs.iter().find_map(|output| {
            let target = self.voices.get(&output.to)?;
            Some(target.frames())
        });
        if let Some(rate) = rate {
            voice.stretch.apply(&mut block, voice.out_channels, rate);
        }
        for output in &mut voice.outputs {
            let Some(target) = self.voices.get_mut(&output.to) else {
                continue;
            };
            let size = target.frames() * target.channels;
            target.block.resize(size, 0.0);
            output.add(&block, &mut target.block, &volumes);
        }
        // Its memory is used again in the next pass.
        voice.block = block;
    }
}
