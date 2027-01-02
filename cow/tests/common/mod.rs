//! A volume in memory or in a file, and what there is in it.

#![allow(dead_code)]

use cow::hash::sha256;
use cow::{Error, Id, Kind, Source, Volume};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

pub struct Image(pub File);

impl Source for Image {
    type Error = io::ErrorKind;

    fn size(&self) -> u64 {
        self.0.metadata().unwrap().len()
    }

    fn read(&mut self, at: u64, data: &mut [u8]) -> Result<(), io::ErrorKind> {
        assert!(at % 512 == 0 && data.len() % 512 == 0, "not in sectors");
        self.0.read_exact_at(data, at).map_err(|error| error.kind())
    }
}

/// Only what is not zeros, by sectors.
#[derive(Clone)]
pub struct Memory {
    pub size: u64,
    pub sectors: BTreeMap<u64, [u8; 512]>,
}

impl Source for Memory {
    type Error = ();

    fn size(&self) -> u64 {
        self.size
    }

    fn read(&mut self, at: u64, data: &mut [u8]) -> Result<(), ()> {
        assert!(at % 512 == 0 && data.len() % 512 == 0, "not in sectors");
        assert!(at + data.len() as u64 <= self.size, "outside");
        for (number, sector) in (at / 512..).zip(data.as_chunks_mut::<512>().0) {
            *sector = *self.sectors.get(&number).unwrap_or(&[0; 512]);
        }
        Ok(())
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Each file with what it is, as `make.py` writes it: size and SHA-256, or where a link leads.
pub type Tree = BTreeMap<String, (char, String, i128)>;

pub fn read_all<S: Source>(volume: &mut Volume<S>) -> Result<Tree, Error<S::Error>> {
    let mut found = Tree::new();
    let root = volume.root();
    walk(volume, root, "", &mut found)?;
    Ok(found)
}

fn walk<S: Source>(
    volume: &mut Volume<S>,
    folder: Id,
    path: &str,
    found: &mut Tree,
) -> Result<(), Error<S::Error>> {
    for item in volume.list(folder)? {
        let path = format!("{path}{}", String::from_utf8_lossy(&item.name));
        // A damaged volume may have folders inside themselves.
        if path.len() > 2000 || found.len() > 20_000 {
            return Err(Error::Damaged);
        }
        let node = volume.node(item.id)?;
        let time = i128::from(node.modified.seconds) * 1_000_000_000
            + i128::from(node.modified.nanoseconds);
        let (kind, about) = match node.kind {
            Kind::Folder => {
                walk(volume, item.id, &format!("{path}/"), found)?;
                ('D', "-".into())
            }
            Kind::Link => {
                let target = volume.target(item.id)?;
                ('L', String::from_utf8_lossy(&target).into())
            }
            Kind::File => {
                // By odd pieces, which do not match any block.
                let (mut data, mut piece) = (Vec::new(), vec![0; 77_777]);
                loop {
                    match volume.read(item.id, data.len() as u64, &mut piece)? {
                        0 => break,
                        count => data.extend_from_slice(&piece[..count]),
                    }
                    if data.len() > 64 << 20 {
                        return Err(Error::Damaged);
                    }
                }
                ('F', format!("{} {}", data.len(), hex(&sha256(&data))))
            }
            Kind::Other => continue,
        };
        found.insert(path, (kind, about, time));
    }
    Ok(())
}

pub fn expected(text: &str) -> Tree {
    let lines = text.lines().map(|line| {
        let parts: Vec<&str> = line.split('\t').collect();
        let kind = parts[0].chars().next().unwrap();
        (
            parts[1].into(),
            (kind, parts[2].into(), parts[3].parse().unwrap()),
        )
    });
    lines.collect()
}

pub fn compare(found: &Tree, expected: &Tree) {
    let names = found.keys().chain(expected.keys());
    let wrong: Vec<_> = names
        .filter(|&name| found.get(name) != expected.get(name))
        .map(|name| (name, found.get(name), expected.get(name)))
        .take(10)
        .collect();
    assert!(wrong.is_empty(), "found and expected: {wrong:#?}");
    assert!(!found.is_empty());
}
