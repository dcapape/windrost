//! Walks the whole volume and says what is wrong with it.

use super::super::fat::Entry;
use super::index::{self, Item};
use super::record::{
    BITMAP, DIRECTORY, File, IN_USE, INDEX_ALLOCATION, INDEX_ROOT, REPARSE, Record, Run, Value,
    total, u64_at,
};
use super::{
    BAD, DOS, EXTEND, FIRST_USER, MFT, MIRRORED, NAME, NAME_LENGTH, NAME_SPACE, NAME_SUMMARY, ROOT,
    Result, Segment, Volume, number_of,
};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// What is being gathered.
struct Findings {
    problems: Vec<String>,
    /// The clusters that are of someone, one bit for each.
    used: Vec<u8>,
}

impl Findings {
    fn say(&mut self, path: &str, what: &str) {
        self.problems.push(alloc::format!("{path}: {what}"));
    }

    fn claim(&mut self, path: &str, runs: &[Run], clusters: u32) {
        for run in runs {
            let Some(place) = run.place else { continue };
            if place as u64 + run.count as u64 > clusters as u64 {
                return self.say(path, "tiene datos fuera del disco");
            }
            for cluster in place..place + run.count {
                let (at, mask) = (cluster as usize / 8, 1 << (cluster % 8));
                if self.used[at] & mask != 0 {
                    return self.say(path, "comparte datos con otro");
                }
                self.used[at] |= mask;
            }
        }
    }
}

/// What another system would find going over the records, without trusting the folders.
pub struct Survey {
    /// Each name with its file.
    pub files: Vec<(String, Entry)>,
    /// Files that cannot be read.
    pub broken: usize,
    /// Clusters that would end up being of two files.
    pub problems: Vec<String>,
}

impl Volume {
    /// For a volume that was cut without a journal: what can still be saved of it.
    pub fn survey(&mut self) -> Result<Survey> {
        let mut findings = Findings {
            problems: Vec::new(),
            used: alloc::vec![0; (self.clusters as usize).div_ceil(8)],
        };
        let (mut files, mut broken) = (Vec::new(), 0);
        for number in 0..self.records {
            if !self.is_used(number)? {
                continue;
            }
            let record = match self.read_raw(number).and_then(|raw| Record::decode(&raw)) {
                Ok(record) => record,
                Err(_) => {
                    broken += 1;
                    continue;
                }
            };
            if record.flags & IN_USE == 0 || record.base != 0 {
                continue;
            }
            let Ok(file) = self.load(number) else {
                broken += 1;
                continue;
            };
            let path = alloc::format!("registro {number}");
            findings.claim(&path, &file.list, self.clusters);
            for attr in &file.attrs {
                if let Value::Stored(stored) = &attr.value {
                    findings.claim(&path, &stored.runs, self.clusters);
                }
            }
            // Those of the volume itself may have neither contents nor others inside.
            let has_something = file.is_directory() || file.find(super::DATA, "").is_some();
            if number >= FIRST_USER && has_something {
                for name in file.names().filter(|name| name[NAME_SPACE] != DOS) {
                    files.push((index::text(name), self.entry(&file, name)?));
                }
            }
        }
        for cluster in 0..self.clusters {
            let is_of_someone = findings.used[cluster as usize / 8] & 1 << (cluster % 8) != 0;
            if is_of_someone && !self.is_cluster_used(cluster)? {
                let text = alloc::format!("el grupo {cluster} tiene datos y figura libre");
                findings.problems.push(text);
                break;
            }
        }
        Ok(Survey {
            files,
            broken,
            problems: findings.problems,
        })
    }

    pub fn check(&mut self) -> Result<Vec<String>> {
        self.refresh_names()?;
        let mut findings = Findings {
            problems: Vec::new(),
            used: alloc::vec![0; (self.clusters as usize).div_ceil(8)],
        };
        // Each file, with the names it has that still have not been seen in any folder.
        let mut files = BTreeMap::new();
        // And the records that complete one, with how many times they are named.
        let mut others = BTreeMap::new();
        // The security descriptors that they say, and one of the files that say it.
        let mut security = BTreeMap::new();
        for number in 0..self.records {
            let is_used = self.is_used(number)?;
            let path = alloc::format!("registro {number}");
            let Ok(record) = self.read_raw(number).and_then(|raw| Record::decode(&raw)) else {
                findings.say(&path, "no se puede leer");
                continue;
            };
            if is_used != (record.flags & IN_USE != 0) {
                findings.say(&path, "no se sabe si se usa");
            }
            if !is_used {
                continue;
            }
            if record.base != 0 {
                others.insert(number, 0);
                continue;
            }
            let Ok(file) = self.load(number) else {
                findings.say(&path, "le falta algún trozo");
                continue;
            };
            self.check_file(&path, &file, &mut findings)?;
            if record.links as usize != file.names().count() {
                findings.say(&path, "no cuadra cuántos nombres tiene");
            }
            files.insert(number, file.names().count());
            if let Some(id) = Self::security_number(&file) {
                security.entry(id).or_insert(number);
            }
        }
        for number in files.keys().copied().collect::<Vec<_>>() {
            let file = self.load(number)?;
            for (other, _) in &file.others {
                match others.get_mut(other) {
                    Some(count) => *count += 1,
                    None => findings.say(
                        &alloc::format!("registro {number}"),
                        "nombra otro que no es",
                    ),
                }
            }
        }
        for (number, count) in others {
            if count != 1 {
                findings.say(
                    &alloc::format!("registro {number}"),
                    "completa a otro que no lo sabe",
                );
            }
        }

        let mut links = Vec::new();
        let mut folders = alloc::vec![(String::from("C:"), ROOT)];
        while let Some((path, number)) = folders.pop() {
            self.check_folder(
                &path,
                number,
                &mut files,
                &mut folders,
                &mut links,
                &mut findings,
            )?;
        }
        for (number, left) in files {
            // The spare ones of the volume have no name.
            if left > 0 && !(12..FIRST_USER).contains(&number) {
                findings.say(
                    &alloc::format!("registro {number}"),
                    "no está en su carpeta",
                );
            }
        }
        self.check_links(links, &mut findings)?;
        self.check_mirror(&mut findings)?;
        findings.problems.extend(self.check_security(&security)?);

        let (mut lost, mut taken) = (0, 0);
        for cluster in 0..self.clusters {
            let is_marked = self.is_cluster_used(cluster)?;
            let is_of_someone = findings.used[cluster as usize / 8] & 1 << (cluster % 8) != 0;
            lost += (is_marked && !is_of_someone) as u32;
            taken += (!is_marked && is_of_someone) as u32;
        }
        if lost > 0 {
            let text = alloc::format!("{lost} grupos ocupados que no son de nadie");
            findings.problems.push(text);
        }
        if taken > 0 {
            let text = alloc::format!("{taken} grupos con datos que figuran libres");
            findings.problems.push(text);
        }
        Ok(findings.problems)
    }

    fn check_file(&mut self, path: &str, file: &File, findings: &mut Findings) -> Result {
        let unit = self.unit() as u64;
        if file.standard().is_err() {
            findings.say(path, "no tiene datos básicos");
        }
        findings.claim(path, &file.list, self.clusters);
        for attr in &file.attrs {
            let Value::Stored(stored) = &attr.value else {
                continue;
            };
            findings.claim(path, &stored.runs, self.clusters);
            let is_right = stored.allocated == total(&stored.runs) * unit
                && stored.size <= stored.allocated
                && stored.valid <= stored.size;
            if !is_right && file.number != BAD {
                findings.say(path, "no cuadran sus tamaños");
            }
        }
        let is_folder = file.flags & DIRECTORY != 0;
        if is_folder != file.find(INDEX_ROOT, index::NAMES.name).is_some() {
            findings.say(path, "no se sabe si es una carpeta");
        }
        Ok(())
    }

    fn check_folder(
        &mut self,
        path: &str,
        number: u64,
        files: &mut BTreeMap<u64, usize>,
        folders: &mut Vec<(String, u64)>,
        links: &mut Vec<Vec<u8>>,
        findings: &mut Findings,
    ) -> Result {
        let folder = self.load(number)?;
        let Ok((items, blocks)) = self.walk(&folder, index::NAMES) else {
            findings.say(path, "no se puede leer");
            return Ok(());
        };
        if !self.is_sorted(index::NAMES, &items) {
            findings.say(path, "está desordenada");
        }
        self.check_blocks(path, &folder, blocks, findings)?;
        for item in items {
            let path = alloc::format!("{path}\\{}", index::text(&item.key));
            let number = number_of(item.reference());
            let Some(left) = files.get_mut(&number) else {
                findings.say(&path, "lleva a un archivo que no hay");
                continue;
            };
            *left = left.saturating_sub(1);
            let file = self.load(number)?;
            if file.reference() != item.reference() {
                findings.say(&path, "lleva a otro archivo");
                continue;
            }
            self.check_name(&path, &folder, &file, &item, findings)?;
            if file.find(REPARSE, "").is_some() {
                let data = self.value(file.find(REPARSE, "").expect("se acaba de ver"))?;
                let mut key = data.get(..4).unwrap_or_default().to_vec();
                key.extend(file.reference().to_le_bytes());
                links.push(key);
            }
            if file.is_directory() && number != ROOT {
                folders.push((path, number));
            }
        }
        Ok(())
    }

    fn check_name(
        &mut self,
        path: &str,
        folder: &File,
        file: &File,
        item: &Item,
        findings: &mut Findings,
    ) -> Result {
        let is_it = |name: &&[u8]| {
            u64_at(name, 0) == folder.reference()
                && name[NAME..] == item.key[NAME..]
                && name[NAME_SPACE] == item.key[NAME_SPACE]
        };
        if u64_at(&item.key, 0) != folder.reference() || file.names().find(is_it).is_none() {
            findings.say(path, "no es el nombre que tiene");
        }
        // Windows does not always keep it up to date, and MS-DOS names even less.
        let summary = self.summary(file)?;
        let is_ours = file.number >= FIRST_USER && item.key[NAME_SPACE] == 0;
        if is_ours && item.key[NAME_SUMMARY..NAME_LENGTH] != summary {
            findings.say(path, "la carpeta dice otra cosa de él");
        }
        Ok(())
    }

    /// The blocks that an index uses are those that it says.
    fn check_blocks(
        &mut self,
        path: &str,
        folder: &File,
        mut blocks: Vec<u64>,
        findings: &mut Findings,
    ) -> Result {
        let name = index::NAMES.name;
        let Some(bits) = folder.find(BITMAP, name) else {
            if !blocks.is_empty() || folder.find(INDEX_ALLOCATION, name).is_some() {
                findings.say(path, "no se sabe qué bloques usa");
            }
            return Ok(());
        };
        let bits = self.value(bits)?;
        let each = self.block_step(folder, index::NAMES)?;
        blocks.sort_unstable();
        let is_marked = |&block: &u64| bits[block as usize / 8] & 1 << (block % 8) != 0;
        let marked = (0..bits.len() as u64 * 8).filter(is_marked);
        if !marked.map(|block| block * each).eq(blocks) {
            findings.say(path, "usa otros bloques que los que dice");
        }
        Ok(())
    }

    fn check_links(&mut self, mut links: Vec<Vec<u8>>, findings: &mut Findings) -> Result {
        let extend = self.load(EXTEND)?;
        let list = self.search(&extend, index::NAMES, &index::name_key("$Reparse"))?;
        let Some(list) = list else { return Ok(()) };
        let list = self.load(number_of(list.reference()))?;
        let items = self.items(&list, index::LINKS)?;
        if !self.is_sorted(index::LINKS, &items) {
            findings.say("lista de enlaces", "está desordenada");
        }
        let mut listed: Vec<Vec<u8>> = items.into_iter().map(|item| item.key).collect();
        links.sort_unstable();
        // One with several names is there once.
        links.dedup();
        listed.sort_unstable();
        if links != listed {
            findings.say("lista de enlaces", "no son los que hay");
        }
        Ok(())
    }

    fn check_mirror(&mut self, findings: &mut Findings) -> Result {
        for number in MFT..MIRRORED {
            let raw = self.read_raw(number)?;
            let mut copy = alloc::vec![0; raw.len()];
            let sectors = (raw.len() / super::SECTOR) as u32;
            let segment = Segment {
                sector: self.sector_of(self.mirror) + number as u32 * sectors,
                skip: 0,
                length: raw.len(),
            };
            self.journal.read_segment(&segment, &mut copy)?;
            if raw != copy {
                findings.say(&alloc::format!("registro {number}"), "su copia es distinta");
            }
        }
        Ok(())
    }
}
