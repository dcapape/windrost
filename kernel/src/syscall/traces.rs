//! What is asked of traces.

use super::*;
use crate::trace::{self, Emitted, Provider, Reader};
use comun::etl::Zone;
use comun::trace::{
    Enable, EventHeader, LARGEST_EVENT, Piece, Settings, TEXT, operation, question,
};

/// Of the pieces of an event: `MAX_EVENT_DATA_DESCRIPTORS`, and the extra ones.
const MOST_PIECES: usize = 128 + 8;
/// Of the lists of a filter.
const MOST_IN_FILTER: u32 = 64;
const MOST_FILTER: u32 = 1024;

type Extras = Vec<(u16, Vec<u8>)>;

impl Call<'_> {
    pub fn trace(&self) -> Result<Status> {
        let provider = || names::cast::<Provider>(self.object_for(1, 0)?);
        match self.arg(0)? as u32 {
            operation::START => {
                let mut settings: Settings = self.read(self.arg(1)?)?;
                let name = self.units_at(settings.name, settings.name_length)?;
                let file = self.units_at(settings.file, settings.file_length)?;
                let zone: Zone = match settings.zone {
                    0 => [0; _],
                    at => self.read(at)?,
                };
                trace::start(&mut settings, name, file, zone)?;
                self.write(self.arg(1)?, settings)?;
            }
            operation::CONTROL => {
                let settings: Settings = self.read(self.arg(2)?)?;
                let name = self.units_at(settings.name, settings.name_length)?;
                let file = self.units_at(settings.file, settings.file_length)?;
                let what = self.arg(1)? as u32;
                let (mut facts, name, file) = trace::control(what, &settings, &name, file)?;
                (facts.name, facts.file) = (settings.name, settings.file);
                facts.name_length = self.give_units(settings.name, &name)?;
                facts.file_length = self.give_units(settings.file, &file)?;
                self.write(self.arg(2)?, facts)?;
            }
            operation::LIST => {
                let all = trace::list();
                let room = self.arg(2)? as u32 as usize;
                self.write_many(self.arg(1)?, &all[..all.len().min(room)])?;
                self.write(self.arg(3)?, all.len() as u32)?;
            }
            operation::ENABLE => {
                let new: Enable = self.read(self.arg(2)?)?;
                let is_too_much = new.process_count > MOST_IN_FILTER
                    || new.event_count > MOST_IN_FILTER
                    || new.filter_size > MOST_FILTER;
                if is_too_much {
                    return Err(Status::INVALID_PARAMETER);
                }
                let processes = self.read_many(new.processes, new.process_count as usize)?;
                let events = self.read_many(new.events, new.event_count as usize)?;
                let filter: Vec<u8> = self.read_many(new.filter, new.filter_size as usize)?;
                trace::enable(self.arg(1)? as u32, &new, processes, events, &filter)?;
            }
            operation::REGISTER => {
                let new = self.read(self.arg(2)?)?;
                let provider = trace::register(self.process, &new);
                self.insert(self.arg(1)?, Object::Extra(provider), 0)?;
            }
            operation::STATE => self.write(self.arg(2)?, provider()?.state())?,
            operation::NEXT_NOTICE => {
                let (notice, data) = provider()?.next_notice().ok_or(Status::NO_MORE_ENTRIES)?;
                self.write(self.arg(2)?, notice)?;
                if data.len() > self.arg(4)? as u32 as usize {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                self.write_many(self.arg(3)?, &data)?;
            }
            operation::WRITE => {
                let provider = provider()?;
                let (header, extras, data) = self.event()?;
                let event = Emitted {
                    processor: header.size,
                    header: self.dated(header, 0),
                    extras: &extras,
                    data: &data,
                };
                trace::write(&provider, &event)?;
            }
            operation::WRITE_TO => {
                let (header, extras, data) = self.event()?;
                let event = Emitted {
                    processor: header.size,
                    header: self.dated(header, header.time),
                    extras: &extras,
                    data: &data,
                };
                trace::write_to(self.arg(1)? as u32, &event)?;
            }
            operation::OPEN_READER => {
                let name = self.units_at(self.arg(2)?, self.arg(3)? as u32)?;
                let (reader, header) = trace::read(&name)?;
                self.write(self.arg(4)?, header)?;
                self.insert(self.arg(1)?, Object::Extra(reader), 0)?;
            }
            operation::READ => {
                let reader = names::cast::<Reader>(self.object_for(1, 0)?)?;
                let until = self.deadline(self.arg(4)?)?;
                let block = reader.next(self.thread, until)?;
                let block = block.ok_or(Status::NO_MORE_ENTRIES)?;
                if block.len() > self.arg(3)? as u32 as usize {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                let target = self.arg(2)?;
                self.process.space.lock().write(target, &block)?;
            }
            operation::PROVIDERS => {
                let answer = match self.arg(1)? as u32 {
                    question::LIST => trace::providers(),
                    question::INFO => trace::info_of(self.read(self.arg(2)?)?)?,
                    _ => return Err(Status::INVALID_PARAMETER),
                };
                return self.give(3, &answer);
            }
            operation::WAIT_TOLD => {
                let guid = self.read(self.arg(1)?)?;
                trace::wait_told(self.thread, guid, self.arg(2)? as u32)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    fn units_at(&self, address: u64, length: u32) -> Result<String> {
        if length as usize > TEXT {
            return Err(Status::INVALID_PARAMETER);
        }
        let units: Vec<u16> = self.read_many(address, length as usize)?;
        String::from_utf16(&units).map_err(|_| Status::OBJECT_NAME_INVALID)
    }

    fn give_units(&self, address: u64, text: &str) -> Result<u32> {
        let units: Vec<u16> = text.encode_utf16().take(TEXT).collect();
        if address != 0 {
            self.write_many(address, &units)?;
        }
        Ok(units.len() as u32)
    }

    /// Who emits it, and when if it is not said.
    fn dated(&self, header: EventHeader, time: i64) -> EventHeader {
        const UNITS_PER_TICK: i64 = time::TICK as i64;
        let times = self.thread.usage.times();
        EventHeader {
            size: size_of::<EventHeader>() as u16,
            thread: self.thread.id as u32,
            process: self.process.id as u32,
            time,
            kernel_time: (times.kernel / UNITS_PER_TICK) as u32,
            user_time: (times.user / UNITS_PER_TICK) as u32,
            ..header
        }
    }

    /// An event, with its extra pieces and all its data together.
    fn event(&self) -> Result<(EventHeader, Extras, Vec<u8>)> {
        let header = self.read(self.arg(2)?)?;
        let count = self.arg(4)? as u32 as usize;
        if count > MOST_PIECES {
            return Err(Status::INVALID_PARAMETER);
        }
        let pieces: Vec<Piece> = self.read_many(self.arg(3)?, count)?;
        let sizes = pieces.iter().map(|piece| piece.size as usize);
        if sizes.sum::<usize>() > LARGEST_EVENT {
            return Err(Status::BUFFER_OVERFLOW);
        }
        let (mut extras, mut data) = (Extras::new(), Vec::new());
        let space = self.process.space.lock();
        for piece in pieces {
            let size = piece.size as usize;
            let target = match piece.kind {
                0 => &mut data,
                kind => {
                    extras.push((kind as u16, Vec::new()));
                    match extras.last_mut() {
                        Some((_, data)) => data,
                        None => continue,
                    }
                }
            };
            let start = target.len();
            target.resize(start + size, 0);
            space.read(piece.at, &mut target[start..])?;
        }
        Ok((header, extras, data))
    }
}
