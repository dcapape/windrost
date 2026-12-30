//! Reading an archive, whatever it is: what it has inside goes one by one to whoever asks.

use crate::passphrase::Passphrase;
use crate::{Failure, Result, time};
use compcol::Algorithm;
use compcol::io::DecoderReader;
use flate2::read::MultiGzDecoder;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek};
use tar::EntryType;
use zip::ZipArchive;
use zip::extra_fields::ExtraField;

pub enum Kind {
    File,
    Folder,
    /// Where it leads.
    Symlink(String),
    /// Another name of this file of the archive.
    Hard(String),
    /// Devices and the like.
    Other,
}

pub struct Item {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub mode: u32,
    /// In seconds since 1970.
    pub time: i64,
    pub owner: String,
    pub group: String,
}

type Visit<'a> = &'a mut dyn FnMut(&Item, &mut dyn Read) -> Result;

const BUFFER: usize = 1 << 18;

/// Goes over what is in an archive. `-` is the input. If only the names matter, `opens` is `false`:
/// that way, the password is not asked for if they can be known without it.
pub fn read(archive: &str, passphrase: &Passphrase, opens: bool, visit: Visit) -> Result {
    if archive == "-" {
        let mut input = BufReader::with_capacity(BUFFER, io::stdin());
        let start = input.fill_buf()?;
        let is_seven = start.starts_with(sevenzip::SIGNATURE);
        if !is_seven && !start.starts_with(b"PK") {
            return read_tar(input, visit);
        }
        // What there is in a zip or in a 7z is at its end.
        let mut data = Vec::new();
        input.read_to_end(&mut data)?;
        return match is_seven {
            true => read_seven(&data, passphrase, opens, visit),
            false => read_zip(Cursor::new(data), passphrase, opens, visit),
        };
    }
    let cannot = |error: io::Error| {
        let error = ordenes::line::explain(&error);
        Failure(format!(
            "Error opening archive: Failed to open '{archive}': {error}"
        ))
    };
    let mut input = BufReader::with_capacity(BUFFER, File::open(archive).map_err(cannot)?);
    let start = input.fill_buf().map_err(cannot)?;
    if start.starts_with(sevenzip::SIGNATURE) {
        let size = input.get_ref().metadata()?.len();
        let mut data = Vec::new();
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        data.try_reserve_exact(size)
            .map_err(|_| Failure("Out of memory".into()))?;
        input.read_to_end(&mut data)?;
        return read_seven(&data, passphrase, opens, visit);
    }
    match start.starts_with(b"PK") {
        true => read_zip(input, passphrase, opens, visit),
        false => read_tar(input, visit),
    }
}

/// What a file of a 7z has inside.
struct Content<'a, 'b>(&'a mut sevenzip::Content<'b>);

impl Read for Content<'_, '_> {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        let problem = |error| io::Error::other(crate::seven_problem(error));
        self.0.read(target).map_err(problem)
    }
}

fn read_seven(data: &[u8], passphrase: &Passphrase, opens: bool, visit: Visit) -> Result {
    const FOLDER: u32 = 0x10;
    /// The upper half has the permissions of Unix, and what it is.
    const UNIX: u32 = 0x8000;
    const SYMLINK: u32 = 0o120_000;
    let is_symlink = |entry: &sevenzip::Entry| {
        let attributes = entry.attributes.unwrap_or_default();
        attributes & UNIX != 0 && attributes >> 16 & 0o170_000 == SYMLINK
    };
    let mut archive = match sevenzip::open(data, passphrase.given()) {
        // The names are encrypted too.
        Err(sevenzip::Error::NeedsPassword) => sevenzip::open(data, Some(passphrase.get()?))?,
        archive => archive?,
    };
    if archive.is_encrypted() && (opens || archive.entries.iter().any(is_symlink)) {
        archive.set_password(passphrase.get()?);
    }
    archive.visit(data, |entry, content| {
        let attributes = entry.attributes.unwrap_or_default();
        let is_folder = entry.is_folder || attributes & FOLDER != 0;
        let unix = (attributes & UNIX != 0).then_some(attributes >> 16);
        let default = if is_folder { 0o755 } else { 0o644 };
        let mut content = Content(content);
        let mut item = Item {
            // 7-Zip writes them with `/`, but others do it with that of Windows.
            name: entry.name.replace('\\', "/"),
            kind: if is_folder { Kind::Folder } else { Kind::File },
            size: entry.size as u64,
            mode: unix.map_or(default, |mode| mode & 0o7777),
            time: entry.time.map_or(0, time::from_file_time),
            owner: "0".into(),
            group: "0".into(),
        };
        if is_folder && !item.name.ends_with('/') {
            item.name.push('/');
        }
        if is_symlink(entry) {
            let mut target = Vec::new();
            (&mut content).take(1 << 16).read_to_end(&mut target)?;
            item.kind = Kind::Symlink(text(&target));
        }
        visit(&item, &mut content)
    })
}

/// Removes the compression, which is known by how it starts.
fn unpacked(mut input: impl BufRead + 'static) -> Result<Box<dyn Read>> {
    use compcol::{bzip2::Bzip2, lzma::Lzma, xz::Xz, zstd::Zstd};
    let start = input.fill_buf()?;
    let start = &start[..start.len().min(6)];
    Ok(match start {
        [0x1f, 0x8b, ..] => Box::new(MultiGzDecoder::new(input)),
        [b'B', b'Z', b'h', ..] => Box::new(DecoderReader::new(input, Bzip2::decoder())),
        [0xfd, b'7', b'z', b'X', b'Z', 0] => Box::new(DecoderReader::new(input, Xz::decoder())),
        [0x28, 0xb5, 0x2f, 0xfd, ..] => Box::new(DecoderReader::new(input, Zstd::decoder())),
        [0x5d, 0, 0, ..] => Box::new(DecoderReader::new(input, Lzma::decoder())),
        _ => Box::new(input),
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn read_tar(input: impl BufRead + 'static, visit: Visit) -> Result {
    let bad = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof => Failure("Truncated tar archive".into()),
        _ => Failure(format!(
            "Error opening archive: Unrecognized archive format ({error})"
        )),
    };
    let input = BufReader::with_capacity(BUFFER, unpacked(input)?);
    let mut archive = tar::Archive::new(input);
    for entry in archive.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let header = entry.header();
        let link = || text(&entry.link_name_bytes().unwrap_or_default());
        let kind = match header.entry_type() {
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => Kind::File,
            EntryType::Directory => Kind::Folder,
            EntryType::Symlink => Kind::Symlink(link()),
            EntryType::Link => Kind::Hard(link()),
            // What it says is of the whole archive.
            EntryType::XGlobalHeader => continue,
            _ => Kind::Other,
        };
        let name = |name: Option<&[u8]>, number: io::Result<u64>| match name {
            Some(name) if !name.is_empty() => text(name),
            _ => number.unwrap_or_default().to_string(),
        };
        let item = Item {
            name: text(&entry.path_bytes()),
            kind,
            size: entry.size(),
            mode: header.mode().unwrap_or(0o644),
            time: header.mtime().unwrap_or_default() as i64,
            owner: name(header.username_bytes(), header.uid()),
            group: name(header.groupname_bytes(), header.gid()),
        };
        visit(&item, &mut entry)?;
    }
    Ok(())
}

fn read_zip(input: impl Read + Seek, passphrase: &Passphrase, opens: bool, visit: Visit) -> Result {
    const KIND: u32 = 0o170000;
    let mut archive = ZipArchive::new(input)?;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        let (is_encrypted, is_symlink) = (entry.encrypted(), entry.is_symlink());
        drop(entry);
        let mut entry = match is_encrypted {
            false => archive.by_index(index)?,
            true if opens || is_symlink => {
                archive.by_index_decrypt(index, passphrase.get()?.as_bytes())?
            }
            true => archive.by_index_raw(index)?,
        };
        // The one with the zone is better than the other, which is local and has two-second steps.
        let exact = entry.extra_data_fields().find_map(|field| match field {
            ExtraField::ExtendedTimestamp(times) => times.mod_time(),
            _ => None,
        });
        let local = entry.last_modified().and_then(|time| {
            time::from_local([
                time.year(),
                time.month().into(),
                time.day().into(),
                time.hour().into(),
                time.minute().into(),
                time.second().into(),
            ])
        });
        let is_folder = entry.is_dir();
        let default = if is_folder { 0o755 } else { 0o644 };
        let mut item = Item {
            // Some programs of Windows write them with theirs.
            name: entry
                .name()
                .map_or_else(|_| text(entry.name_raw()), |name| name.replace('\\', "/")),
            kind: if is_folder { Kind::Folder } else { Kind::File },
            size: entry.size(),
            mode: entry.unix_mode().map_or(default, |mode| mode & !KIND),
            time: exact.map(|time| time as i64).or(local).unwrap_or_default(),
            owner: "0".into(),
            group: "0".into(),
        };
        if is_symlink {
            let mut target = Vec::new();
            (&mut entry).take(1 << 16).read_to_end(&mut target)?;
            item.kind = Kind::Symlink(text(&target));
        }
        visit(&item, &mut entry)?;
    }
    Ok(())
}
