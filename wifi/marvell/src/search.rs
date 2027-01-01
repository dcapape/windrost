//! Looking for networks. It is done in pieces of a few channels: with more, what the chip has to say of
//! them does not fit in its answer.

use crate::entry::CHANNEL;
use crate::orders::attach;
use crate::places::Place;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::{Band, Channel};

/// What part of a search is being done.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stage {
    /// Asking in the channels where anyone can.
    Ask,
    /// Listening in the others.
    Listen,
    /// Asking by its name for one that hides, in those of the others where one that does has been heard.
    AskThere,
}

/// One of its pieces, with the channels of a single band.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Piece {
    channels: Vec<Channel>,
    /// The empty one is for whoever wants to answer.
    names: Vec<Vec<u8>>,
    only_listens: bool,
}

pub(crate) struct Search {
    name: Vec<u8>,
    stage: Stage,
    left: VecDeque<Piece>,
    /// The channels where some network that hides its name has been heard.
    pub hidden: Vec<Channel>,
}

impl Search {
    pub fn new(name: &[u8], places: &[Place], is_in: bool) -> Self {
        const LONGEST: usize = 32;
        let mut search = Self {
            name: name[..name.len().min(LONGEST)].to_vec(),
            stage: Stage::Ask,
            left: VecDeque::new(),
            hidden: Vec::new(),
        };
        search.fill(places, is_in);
        search
    }

    /// The next piece, if there is any. Inside a network they are shorter, to come back to it sooner.
    pub fn next(&mut self, places: &[Place], is_in: bool) -> Option<Piece> {
        loop {
            if let Some(piece) = self.left.pop_front() {
                return Some(piece);
            }
            self.stage = match self.stage {
                Stage::Ask => Stage::Listen,
                Stage::Listen if !self.name.is_empty() => Stage::AskThere,
                _ => return None,
            };
            self.fill(places, is_in);
        }
    }

    fn fill(&mut self, places: &[Place], is_in: bool) {
        /// The ones where almost all the networks are: each one goes alone.
        const FULL: [u8; 3] = [1, 6, 11];
        /// When only one answers.
        const MOST: usize = 14;
        let is_there = |place: &&Place| match self.stage {
            Stage::Ask => !place.is_quiet,
            Stage::Listen => place.is_quiet,
            Stage::AskThere => place.is_quiet && self.hidden.contains(&place.channel),
        };
        let name = self.name.clone();
        let names = match self.stage {
            Stage::Ask if !name.is_empty() => Vec::from([Vec::new(), name]),
            Stage::AskThere => Vec::from([name]),
            _ => Vec::from([Vec::new()]),
        };
        let size = match self.stage {
            Stage::AskThere => MOST,
            _ if is_in => 2,
            _ => 4,
        };
        let is_full = |one: &Channel| size != MOST && FULL.contains(&one.number);
        for band in [Band::Two, Band::Five] {
            let all = places.iter().filter(is_there).map(|one| one.channel);
            let all = all.filter(|one| one.band == band);
            let (alone, others): (Vec<Channel>, Vec<Channel>) = all.partition(is_full);
            for channels in alone.chunks(1).chain(others.chunks(size)) {
                self.left.push_back(Piece {
                    channels: channels.to_vec(),
                    names: names.clone(),
                    only_listens: self.stage == Stage::Listen,
                });
            }
        }
    }
}

/// How the chip wants to be told, which depends on its generation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Dialect {
    /// In the long way, what is found comes apart from the answer.
    pub is_long: bool,
    /// It comes back to its network between two channels.
    pub has_pauses: bool,
}

impl Piece {
    /// In each channel, in milliseconds.
    fn time(&self) -> u16 {
        const ASK: u16 = 40;
        const LISTEN: u16 = 110;
        if self.only_listens { LISTEN } else { ASK }
    }

    /// What it takes at most, in milliseconds.
    pub fn length(&self) -> u64 {
        const PAUSE: u64 = 52;
        self.channels.len() as u64 * (u64::from(self.time()) + PAUSE)
    }

    pub fn write(&self, dialect: Dialect) -> Vec<u8> {
        const NAME: u16 = 0x112;
        const PAUSE: u16 = 0x1C5;
        const KIND: u16 = 0x1CE;
        const RATES: u16 = 1;
        const ANY_KIND: u8 = 3;
        const ONLY_LISTENS: u8 = 1 << 0;
        const ALL_THAT_IS_HEARD: u8 = 1 << 1;
        const HIDDEN_TOO: u8 = 1 << 4;
        let mut order = match dialect.is_long {
            true => Vec::from([0; 4]),
            false => Vec::from([ANY_KIND, 0, 0, 0, 0, 0, 0]),
        };
        for name in &self.names {
            /// How many letters may be missing: with all of them, any name is good.
            const ANY: u8 = 32;
            let missing = if name.is_empty() { ANY } else { 0 };
            attach(&mut order, NAME, &[&[missing], &name[..]].concat());
        }
        if dialect.has_pauses {
            attach(&mut order, PAUSE, &50u16.to_le_bytes());
        }
        if dialect.is_long {
            attach(&mut order, KIND, &[ANY_KIND]);
        }
        let how = match self.only_listens {
            true => ONLY_LISTENS | ALL_THAT_IS_HEARD | HIDDEN_TOO,
            false => ALL_THAT_IS_HEARD,
        };
        let mut channels = Vec::new();
        for one in &self.channels {
            channels.extend([u8::from(one.band == Band::Five), one.number, how]);
            for _ in 0..2 {
                channels.extend(self.time().to_le_bytes());
            }
        }
        attach(&mut order, CHANNEL, &channels);
        let band = self.channels.first().map_or(Band::Two, |one| one.band);
        attach(&mut order, RATES, wifi::station::rates(band));
        order
    }
}
