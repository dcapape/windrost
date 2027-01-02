//! Walks a whole volume and says what is wrong with it.

use super::set::{Found, look};
use super::{Result, Run, Volume};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub struct Inspection {
    pub problems: Vec<String>,
    /// Clusters in use that are of nobody. They do no harm.
    pub lost: u32,
}

/// What is being gone over.
struct Used {
    bits: Vec<u8>,
    count: u32,
}

impl Used {
    /// Notes them down, and says whether nobody had them.
    fn add(&mut self, runs: &[Run]) -> bool {
        let mut were_free = true;
        for run in runs {
            for cluster in run.place..run.place + run.count {
                let at = (cluster - super::FIRST_CLUSTER) as usize;
                let bit = 1 << (at % 8);
                were_free &= self.bits[at / 8] & bit == 0;
                self.count += (self.bits[at / 8] & bit == 0) as u32;
                self.bits[at / 8] |= bit;
            }
        }
        were_free
    }
}

impl Volume {
    pub fn check(&mut self) -> Result<Vec<String>> {
        let Inspection { mut problems, lost } = self.inspect()?;
        if lost > 0 {
            problems.push(format!("{lost} grupos ocupados que no son de nadie"));
        }
        Ok(problems)
    }

    pub(super) fn inspect(&mut self) -> Result<Inspection> {
        let mut problems = Vec::new();
        let mut used = Used {
            bits: alloc::vec![0; self.bits.len()],
            count: 0,
        };
        let root = self.load_folder(self.root)?;
        used.add(&self.bitmap);
        used.add(&root.runs);
        let data = self.folder(self.root)?.as_chunks::<32>().0;
        let table = data.iter().find(|raw| raw[0] == super::set::UPCASE);
        let table = table.map(|raw| (crate::fs::fat::u32_at(raw, 20), super::u64_at(raw, 24)));
        if let Some((first, size)) = table {
            let runs = self.chain(first, Some(self.units_for(size)))?;
            used.add(&runs);
        }
        let mut seen = BTreeSet::new();
        let mut folders = alloc::vec![(String::new(), self.root())];
        while let Some((path, folder)) = folders.pop() {
            let entries = match self.list(&folder) {
                Ok(entries) => entries,
                Err(comun::nt::Status::FILE_CORRUPT) => {
                    problems.push(format!("{path}\\: no se puede leer"));
                    continue;
                }
                Err(error) => return Err(error),
            };
            let first = self.load(folder.location)?.first();
            let data = self.folder(first)?;
            let mut at = 0;
            loop {
                match look(data, at) {
                    Found::File(count) => at += count,
                    Found::Other => at += 1,
                    Found::Wrong => {
                        problems.push(format!("{path}\\: la entrada {at} no vale"));
                        at += 1;
                    }
                    Found::End => break,
                }
            }
            let mut names = BTreeSet::new();
            for entry in entries {
                if matches!(entry.name.as_str(), "." | "..") {
                    continue;
                }
                let path = format!("{path}\\{}", entry.name);
                let units: Vec<u16> = entry.name.encode_utf16().collect();
                if !names.insert(self.upper(&units)) {
                    problems.push(format!("{path}: está dos veces"));
                }
                let file = match self.load(entry.location) {
                    Ok(file) => file,
                    Err(comun::nt::Status::FILE_CORRUPT) => {
                        problems.push(format!("{path}: no se sabe dónde están sus datos"));
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                if file.set.hash() != self.hash(&file.set.name()) {
                    problems.push(format!("{path}: su nombre no cuadra"));
                }
                let first = file.first();
                if !used.add(&file.runs) {
                    // It is what a cut leaves while it was being moved.
                    problems.push(match seen.contains(&first) {
                        true => format!("{path}: está también en otro sitio"),
                        false => format!("{path}: comparte datos con otro"),
                    });
                    continue;
                }
                seen.insert(first);
                for (first, size, is_contiguous) in file.set.others() {
                    let count = self.units_for(size);
                    let runs = match is_contiguous {
                        true => Ok(alloc::vec![Run {
                            at: 0,
                            place: first,
                            count
                        }]),
                        false => self.chain(first, Some(count)),
                    };
                    let is_right = |run: &Run| {
                        let end = run.place as u64 + run.count as u64;
                        self.is_cluster(run.place)
                            && end <= super::FIRST_CLUSTER as u64 + self.clusters as u64
                    };
                    match runs {
                        Ok(runs) if runs.iter().all(is_right) && used.add(&runs) => {}
                        _ => problems.push(format!("{path}: lo que tiene de otros no cuadra")),
                    }
                }
                if entry.is_directory() {
                    folders.push((path, entry));
                }
            }
        }
        let marked: u32 = self.bits.iter().map(|byte| byte.count_ones()).sum();
        Ok(Inspection {
            problems,
            lost: marked.saturating_sub(used.count),
        })
    }
}
