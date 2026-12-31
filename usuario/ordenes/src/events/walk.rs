//! Going through the events of a query, of one or more channels or of a file.

use super::query::Query;
use super::{Event, SECURITY};
use crate::manager::Answer;
use crate::tasks::xml::Node;
use std::collections::VecDeque;
use std::fs;

/// One of the places that they come from.
struct Source {
    channel: String,
    ready: VecDeque<Event>,
    /// The number of the next one to ask for.
    next: u64,
    is_over: bool,
}

/// In order of time when there are several channels.
pub struct Walk {
    query: Query,
    is_backwards: bool,
    sources: Vec<Source>,
}

impl Walk {
    pub fn new(query: Query, is_backwards: bool) -> Answer<Self> {
        let mut sources = Vec::new();
        for channel in query.channels() {
            // The one that is not there, or that cannot be read, is an error from the start.
            super::info(&channel)?;
            if channel.eq_ignore_ascii_case(SECURITY) {
                super::read(&channel, 1, 1, false)?;
            }
            sources.push(Source {
                channel,
                ready: VecDeque::new(),
                next: if is_backwards { u64::MAX } else { 1 },
                is_over: false,
            });
        }
        Ok(Self {
            query,
            is_backwards,
            sources,
        })
    }

    /// Those of a file, which are already known.
    pub fn of(events: Vec<Event>, query: Query, is_backwards: bool) -> Self {
        let mut ready: VecDeque<Event> = events
            .into_iter()
            .filter(|event| query.fits(event))
            .collect();
        if is_backwards {
            ready = ready.into_iter().rev().collect();
        }
        Self {
            query,
            is_backwards,
            sources: vec![Source {
                channel: String::new(),
                ready,
                next: 0,
                is_over: true,
            }],
        }
    }

    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(|source| source.channel.as_str())
    }

    /// Goes on from that number in a channel.
    pub fn start_at(&mut self, channel: &str, number: u64) {
        for source in &mut self.sources {
            if source.channel.eq_ignore_ascii_case(channel) {
                source.ready.clear();
                (source.next, source.is_over) = (number, false);
            }
        }
    }

    /// From the first one, going forwards, or from the last one. `false` if they are of a file.
    pub fn start_again(&mut self) -> bool {
        let first = if self.is_backwards { u64::MAX } else { 1 };
        for source in &mut self.sources {
            if source.channel.is_empty() {
                return false;
            }
            source.ready.clear();
            (source.next, source.is_over) = (first, false);
        }
        true
    }

    /// Leaves behind all that there are now.
    pub fn go_to_end(&mut self) -> Answer {
        for source in &mut self.sources {
            let info = super::info(&source.channel)?;
            source.ready.clear();
            source.next = info.oldest + info.count;
        }
        Ok(())
    }

    /// There may be more now, going forwards.
    pub fn look_again(&mut self) {
        if !self.is_backwards {
            self.sources.iter_mut().for_each(|one| one.is_over = false);
        }
    }

    pub fn take(&mut self) -> Answer<Option<Event>> {
        const SOME: u64 = 512;
        for source in &mut self.sources {
            while source.ready.is_empty() && !source.is_over {
                let some = super::read(&source.channel, source.next, SOME, self.is_backwards)?;
                match some.last() {
                    None => source.is_over = true,
                    Some(last) if self.is_backwards => {
                        source.next = last.record - 1;
                        source.is_over = last.record <= 1;
                    }
                    Some(last) => source.next = last.record + 1,
                }
                let wanted = some.into_iter().filter(|event| self.query.wants(event));
                source.ready.extend(wanted);
            }
        }
        let is_backwards = self.is_backwards;
        let with_one = self
            .sources
            .iter_mut()
            .filter(|source| !source.ready.is_empty());
        let first = with_one.min_by_key(|source| {
            let time = source.ready[0].time;
            if is_backwards { !time } else { time }
        });
        Ok(first.and_then(|source| source.ready.pop_front()))
    }
}

const FILE_NOT_FOUND: u32 = 2;
const EVT_FILE_CORRUPT: u32 = 1500;

/// The events of a file written by `export`.
pub fn load(path: &str) -> Answer<Vec<Event>> {
    let data = fs::read(path).map_err(|error| {
        let code = error.raw_os_error();
        code.map_or(FILE_NOT_FOUND, |code| code as u32)
    })?;
    let node = Node::parse(&String::from_utf8_lossy(&data)).ok_or(EVT_FILE_CORRUPT)?;
    let events = node.children.iter().map(Event::from_node);
    match node.name == "Events" {
        true => events.collect::<Option<_>>().ok_or(EVT_FILE_CORRUPT),
        false => Err(EVT_FILE_CORRUPT),
    }
}

/// Writes them in a file, as XML, which any program can read. Those of Windows with the ending
/// `.evtx` have another format.
pub fn export(walk: &mut Walk, path: &str, is_replaced: bool) -> Answer {
    let mut text = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<Events>\r\n");
    while let Some(event) = walk.take()? {
        text += &event.xml();
        text += "\r\n";
    }
    text += "</Events>\r\n";
    let mut options = fs::OpenOptions::new();
    options.write(true).truncate(is_replaced);
    options.create(is_replaced).create_new(!is_replaced);
    let done = options
        .open(path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
    done.map_err(|error| error.raw_os_error().unwrap_or(5) as u32)
}
