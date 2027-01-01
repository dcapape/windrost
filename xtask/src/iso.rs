//! Minimal ISO 9660 writer with El Torito boot for BIOS and UEFI. Avoids depending on xorriso,
//! which has no official Windows version.

const SECTOR: usize = 2048;
const PVD_LBA: u32 = 16;
const BOOT_RECORD_LBA: u32 = 17;
const TERMINATOR_LBA: u32 = 18;
const PATH_TABLE_L_LBA: u32 = 19;
const PATH_TABLE_M_LBA: u32 = 20;
const CATALOG_LBA: u32 = 21;
const FIRST_FREE_LBA: u32 = 22;

struct Node {
    name: String,
    iso_name: String,
    parent: usize,
    /// `None` if it is a directory.
    data: Option<Vec<u8>>,
    children: Vec<usize>,
    lba: u32,
}

pub struct Iso {
    nodes: Vec<Node>,
}

impl Iso {
    pub fn new() -> Self {
        let root = Node {
            name: String::new(),
            iso_name: "\0".into(),
            parent: 0,
            data: None,
            children: vec![],
            lba: 0,
        };
        Self { nodes: vec![root] }
    }

    /// Adds a file and creates any missing directories.
    pub fn add(&mut self, path: &str, data: Vec<u8>) {
        let (dirs, file) = path.rsplit_once('/').unwrap_or(("", path));
        let mut dir = 0;
        for name in dirs.split('/').filter(|n| !n.is_empty()) {
            dir = match self.child(dir, name) {
                Some(existing) => existing,
                None => self.insert(dir, name, None),
            };
        }
        assert!(self.child(dir, file).is_none(), "{path} is duplicated");
        self.insert(dir, file, Some(data));
    }

    fn child(&self, dir: usize, name: &str) -> Option<usize> {
        let children = &self.nodes[dir].children;
        children
            .iter()
            .copied()
            .find(|&c| self.nodes[c].name == name)
    }

    fn insert(&mut self, parent: usize, name: &str, data: Option<Vec<u8>>) -> usize {
        let mut iso_name: String = name
            .to_ascii_uppercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if data.is_some() {
            iso_name.push_str(";1");
        }
        self.nodes.push(Node {
            name: name.into(),
            iso_name,
            parent,
            data,
            children: vec![],
            lba: 0,
        });
        let id = self.nodes.len() - 1;
        self.nodes[parent].children.push(id);
        id
    }

    /// Where the first file that was added will be, in bytes: after the directories.
    pub fn first_file(&self) -> u64 {
        let directories = self.nodes.iter().filter(|node| node.data.is_none());
        (FIRST_FREE_LBA as u64 + directories.count() as u64) * SECTOR as u64
    }

    /// Generates the image. `bios` and `uefi` are paths of files already added.
    pub fn build(mut self, bios: &str, uefi: &str) -> Vec<u8> {
        // The standard requires the directories sorted, level by level.
        let mut dirs = vec![0];
        let mut next = 0;
        while next < dirs.len() {
            let mut children = std::mem::take(&mut self.nodes[dirs[next]].children);
            children.sort_by(|&a, &b| self.nodes[a].iso_name.cmp(&self.nodes[b].iso_name));
            dirs.extend(children.iter().filter(|&&c| self.nodes[c].data.is_none()));
            self.nodes[dirs[next]].children = children;
            next += 1;
        }

        let mut lba = FIRST_FREE_LBA;
        for &dir in &dirs {
            self.nodes[dir].lba = lba;
            lba += 1;
        }
        for node in &mut self.nodes {
            if let Some(data) = &node.data {
                node.lba = lba;
                lba += data.len().div_ceil(SECTOR) as u32;
            }
        }
        let total = lba;

        let bios = self.find(bios);
        let uefi = self.find(uefi);
        self.patch_boot_info(bios);

        let mut image = vec![0; total as usize * SECTOR];
        let mut put = |lba: u32, bytes: &[u8]| {
            let start = lba as usize * SECTOR;
            image[start..start + bytes.len()].copy_from_slice(bytes);
        };

        let path_table_l = self.path_table(&dirs, false);
        let path_table_m = self.path_table(&dirs, true);
        assert!(path_table_l.len() <= SECTOR, "too many directories");
        put(0, &self.partition_table(uefi));
        put(PVD_LBA, &self.primary_descriptor(total, path_table_l.len()));
        put(BOOT_RECORD_LBA, &boot_record());
        put(TERMINATOR_LBA, b"\xFFCD001\x01");
        put(PATH_TABLE_L_LBA, &path_table_l);
        put(PATH_TABLE_M_LBA, &path_table_m);
        put(CATALOG_LBA, &self.boot_catalog(bios, uefi));
        for &dir in &dirs {
            put(self.nodes[dir].lba, &self.directory(dir));
        }
        for node in &self.nodes {
            if let Some(data) = &node.data {
                put(node.lba, data);
            }
        }
        image
    }

    fn find(&self, path: &str) -> usize {
        path.split('/').fold(0, |dir, name| {
            self.child(dir, name)
                .unwrap_or_else(|| panic!("{path} is not in the image"))
        })
    }

    /// Information table that Limine boot expects at byte 8.
    fn patch_boot_info(&mut self, node: usize) {
        let lba = self.nodes[node].lba;
        let data = self.nodes[node].data.as_mut().unwrap();
        let checksum = data[64..].chunks(4).fold(0u32, |sum, chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum.wrapping_add(u32::from_le_bytes(word))
        });
        let len = data.len() as u32;
        for (i, value) in [PVD_LBA, lba, len, checksum].into_iter().enumerate() {
            data[8 + i * 4..12 + i * 4].copy_from_slice(&value.to_le_bytes());
        }
        data[24..64].fill(0);
    }

    /// MBR with the UEFI image as a partition. The firmware does not need it, but
    /// Limine uses it to recognise which volume it booted from.
    fn partition_table(&self, uefi: usize) -> [u8; 512] {
        let node = &self.nodes[uefi];
        let sectors = node.data.as_ref().unwrap().len().div_ceil(512) as u32;
        let mut mbr = [0; 512];
        let entry = &mut mbr[446..462];
        entry[1..4].fill(0xFF); // no CHS address: the LBA is used
        entry[4] = 0xEF; // EFI system partition
        entry[5..8].fill(0xFF);
        entry[8..12].copy_from_slice(&(node.lba * (SECTOR / 512) as u32).to_le_bytes());
        entry[12..].copy_from_slice(&sectors.to_le_bytes());
        mbr[510..].copy_from_slice(&[0x55, 0xAA]);
        mbr
    }

    fn boot_catalog(&self, bios: usize, uefi: usize) -> Vec<u8> {
        let entry = |node: usize, sectors: u16| {
            let mut e = [0u8; 32];
            e[0] = 0x88; // bootable, no floppy emulation
            e[6..8].copy_from_slice(&sectors.to_le_bytes());
            e[8..12].copy_from_slice(&self.nodes[node].lba.to_le_bytes());
            e
        };
        let mut validation = [0u8; 32];
        validation[0] = 1;
        validation[30..].copy_from_slice(&[0x55, 0xAA]);
        let sum = validation.chunks(2).fold(0u16, |sum, w| {
            sum.wrapping_add(u16::from_le_bytes([w[0], w[1]]))
        });
        validation[28..30].copy_from_slice(&sum.wrapping_neg().to_le_bytes());

        let mut section = [0u8; 32];
        section[..4].copy_from_slice(&[0x91, 0xEF, 1, 0]); // last section: UEFI

        let uefi_len = self.nodes[uefi].data.as_ref().unwrap().len();
        let uefi_sectors = u16::try_from(uefi_len.div_ceil(512)).expect("UEFI image too large");
        [
            validation,
            entry(bios, 4),
            section,
            entry(uefi, uefi_sectors),
        ]
        .concat()
    }

    fn path_table(&self, dirs: &[usize], big_endian: bool) -> Vec<u8> {
        let mut table = vec![];
        for &dir in dirs {
            let node = &self.nodes[dir];
            let parent = dirs.iter().position(|&d| d == node.parent).unwrap() as u16 + 1;
            table.extend([node.iso_name.len() as u8, 0]);
            if big_endian {
                table.extend(node.lba.to_be_bytes());
                table.extend(parent.to_be_bytes());
            } else {
                table.extend(node.lba.to_le_bytes());
                table.extend(parent.to_le_bytes());
            }
            table.extend(node.iso_name.bytes());
            if node.iso_name.len() % 2 == 1 {
                table.push(0);
            }
        }
        table
    }

    fn directory(&self, dir: usize) -> Vec<u8> {
        let node = &self.nodes[dir];
        // SP announces that the entries carry extra data, and ER that they are the
        // long Rock Ridge names (NM).
        let mut extensions = vec![];
        if dir == 0 {
            let (id, description) = (
                "RRIP_1991A",
                "THE ROCK RIDGE INTERCHANGE PROTOCOL PROVIDES SUPPORT FOR POSIX FILE SYSTEM SEMANTICS",
            );
            let (id_size, size) = (id.len() as u8, description.len() as u8);
            extensions.extend(b"SP\x07\x01\xBE\xEF\0");
            extensions.extend([b'E', b'R', 8 + id_size + size, 1, id_size, size, 0, 1]);
            extensions.extend(id.bytes().chain(description.bytes()));
        }
        let mut out = self.record(dir, b"\0", &extensions);
        out.extend(self.record(node.parent, b"\x01", &[]));
        for &child in &node.children {
            let name = &self.nodes[child].name;
            let mut nm = vec![b'N', b'M', 5 + name.len() as u8, 1, 0];
            nm.extend(name.bytes());
            out.extend(self.record(child, self.nodes[child].iso_name.as_bytes(), &nm));
        }
        assert!(out.len() <= SECTOR, "too many files in a directory");
        out
    }

    fn record(&self, id: usize, name: &[u8], system_use: &[u8]) -> Vec<u8> {
        let node = &self.nodes[id];
        let size = node.data.as_ref().map_or(SECTOR, Vec::len) as u32;
        let mut r = vec![0, 0];
        r.extend(both32(node.lba));
        r.extend(both32(size));
        r.extend([126, 1, 1, 0, 0, 0, 0]); // fixed date: reproducible images
        r.push(if node.data.is_none() { 2 } else { 0 });
        r.extend([0, 0]);
        r.extend(both16(1));
        r.push(name.len() as u8);
        r.extend(name);
        if r.len() % 2 == 1 {
            r.push(0);
        }
        r.extend(system_use);
        if r.len() % 2 == 1 {
            r.push(0);
        }
        r[0] = u8::try_from(r.len()).expect("name too long");
        r
    }

    fn primary_descriptor(&self, total: u32, path_table_len: usize) -> Vec<u8> {
        let mut d = vec![0; SECTOR];
        let mut put = |at: usize, bytes: &[u8]| d[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"\x01CD001\x01");
        put(8, &[b' '; 64]);
        put(40, b"WINDROST");
        put(80, &both32(total));
        put(120, &both16(1));
        put(124, &both16(1));
        put(128, &both16(SECTOR as u16));
        put(132, &both32(path_table_len as u32));
        put(140, &PATH_TABLE_L_LBA.to_le_bytes());
        put(148, &PATH_TABLE_M_LBA.to_be_bytes());
        put(156, &self.record(0, b"\0", &[]));
        put(190, &[b' '; 623]);
        for at in [813, 830, 847, 864] {
            put(at, &[b'0'; 16]); // unspecified date
        }
        put(881, &[1]);
        d
    }
}

fn boot_record() -> Vec<u8> {
    let mut d = vec![0; 75];
    d[..7].copy_from_slice(b"\0CD001\x01");
    d[7..30].copy_from_slice(b"EL TORITO SPECIFICATION");
    d[71..75].copy_from_slice(&CATALOG_LBA.to_le_bytes());
    d
}

fn both16(v: u16) -> [u8; 4] {
    let (l, b) = (v.to_le_bytes(), v.to_be_bytes());
    [l[0], l[1], b[0], b[1]]
}

fn both32(v: u32) -> [u8; 8] {
    let mut out = [0; 8];
    out[..4].copy_from_slice(&v.to_le_bytes());
    out[4..].copy_from_slice(&v.to_be_bytes());
    out
}
