//! What ZFS keeps of each file. Since its version 5 they are attributes one after another, in an order
//! that the dataset has in a table. Before, always the same ones.

use super::{Dnode, Set};
use crate::bytes::{u16_at, u32_at, u64_at};
use crate::{Error, Result, Source, Time};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Which number each attribute has in a dataset, and in which order they go.
#[derive(Default)]
pub struct Registry {
    /// Their numbers, and how much each one takes, or zero if it changes.
    sizes: BTreeMap<u16, usize>,
    names: BTreeMap<Vec<u8>, u16>,
    orders: BTreeMap<u64, Vec<u16>>,
}

/// The attributes of one file that are used.
pub struct Attributes {
    pub mode: u64,
    pub size: u64,
    pub links: u64,
    pub modified: Time,
    pub created: Time,
    /// Where a link leads, if it is here.
    pub target: Option<Vec<u8>>,
}

fn time_at(data: &[u8], at: usize) -> Time {
    Time {
        seconds: u64_at(data, at) as i64,
        nanoseconds: u64_at(data, at + 8).min(999_999_999) as u32,
    }
}

impl Registry {
    /// Adds what a group of attributes has. Each one begins with the number of its order.
    fn read<'a>(&self, data: &'a [u8], found: &mut BTreeMap<u16, &'a [u8]>) -> Option<()> {
        const MAGIC: u32 = 0x2F_505A;
        const LENGTHS: usize = 6;
        if u32_at(data, 0) != MAGIC {
            return None;
        }
        let about = u16_at(data, 4);
        let order = self.orders.get(&u64::from(about & 0x3FF))?;
        let mut at = usize::from(about >> 10) * 8;
        let mut lengths = (LENGTHS..at).step_by(2).map(|place| u16_at(data, place));
        for number in order {
            let size = match self.sizes.get(number)? {
                0 => lengths.next()?.into(),
                &size => size,
            };
            found.insert(*number, data.get(at..at + size)?);
            at = (at + size).next_multiple_of(8);
        }
        Some(())
    }

    fn of(&self, groups: &[&[u8]]) -> Option<Attributes> {
        let mut found = BTreeMap::new();
        for group in groups {
            self.read(group, &mut found)?;
        }
        let get = |name: &str| found.get(self.names.get(name.as_bytes())?).copied();
        let number = |name| get(name).map(|data| u64_at(data, 0));
        let time = |name| get(name).map_or(Time::default(), |data| time_at(data, 0));
        Some(Attributes {
            mode: number("ZPL_MODE")?,
            size: number("ZPL_SIZE")?,
            links: number("ZPL_LINKS").unwrap_or(1),
            modified: time("ZPL_MTIME"),
            created: time("ZPL_CRTIME"),
            target: get("ZPL_SYMLINK").map(<[u8]>::to_vec),
        })
    }
}

fn old(data: &[u8]) -> Option<Attributes> {
    const SIZE: usize = 264;
    const LINK: u64 = 0o120_000;
    let rest = data.get(SIZE..)?;
    let (mode, size) = (u64_at(data, 72), u64_at(data, 80));
    let is_link = mode & 0o170_000 == LINK;
    Some(Attributes {
        mode,
        size,
        links: u64_at(data, 96),
        modified: time_at(data, 16),
        created: time_at(data, 48),
        // If it does not fit, it is the contents of the file.
        target: rest
            .get(..usize::try_from(size).ok()?)
            .filter(|_| is_link)
            .map(<[u8]>::to_vec),
    })
}

impl<S: Source> super::Volume<S> {
    /// `master` is where the dataset says where everything of it is.
    pub(super) fn registry(
        &mut self,
        set: &Set,
        number: Option<u64>,
    ) -> Result<Registry, S::Error> {
        let Some(number) = number.filter(|&number| number != 0) else {
            return Ok(Registry::default());
        };
        let mut registry = Registry::default();
        let table = self.dnode(set, number)?;
        let names = self.value(&table, "REGISTRY")?.ok_or(Error::Damaged)?;
        let orders = self.value(&table, "LAYOUTS")?.ok_or(Error::Damaged)?;
        let names = self.dnode(set, names)?;
        for entry in self.entries(&names)? {
            let about = entry.number().ok_or(Error::Damaged)?;
            let (number, size) = (about as u16, (about >> 24) as u16);
            registry.sizes.insert(number, size.into());
            registry.names.insert(entry.name, number);
        }
        let orders = self.dnode(set, orders)?;
        for entry in self.entries(&orders)? {
            let name = str::from_utf8(&entry.name).ok();
            let number = name.and_then(|name| name.parse().ok());
            let order = entry.shorts().ok_or(Error::Damaged)?;
            registry.orders.insert(number.ok_or(Error::Damaged)?, order);
        }
        Ok(registry)
    }

    pub(super) fn attributes(&mut self, set: &Set, file: &Dnode) -> Result<Attributes, S::Error> {
        const OLD: u8 = 17;
        const NEW: u8 = 44;
        let more = match &file.spill {
            Some(pointer) => Some(self.load(pointer)?),
            None => None,
        };
        let found = match file.extra_kind {
            OLD => old(&file.extra),
            NEW => {
                let more = more.as_ref().map(|more| more.as_slice());
                let groups: Vec<&[u8]> = [file.extra.as_slice()].into_iter().chain(more).collect();
                set.registry.of(&groups)
            }
            _ => None,
        };
        found.ok_or(Error::Damaged)
    }
}
