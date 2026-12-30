//! `-c`, `-r` and `-u`.

use crate::options::{Compression, Format, Mode, Options, Step};
use crate::{Failure, Result, complain, extract, read, time};
use compcol::Algorithm;
use compcol::io::EncoderWriter;
use flate2::write::GzEncoder;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufWriter, Cursor, IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tar::{Builder, EntryType, Header};
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipWriter};

/// Where it is written, which has to be closed at the end for the last part to go out.
trait Sink: Write {
    fn close(self: Box<Self>) -> io::Result<()>;
}

impl<W: Write> Sink for BufWriter<W> {
    fn close(mut self: Box<Self>) -> io::Result<()> {
        self.flush()
    }
}

type Inner = Box<dyn Sink>;

impl Sink for GzEncoder<Inner> {
    fn close(self: Box<Self>) -> io::Result<()> {
        self.finish()?.close()
    }
}

impl<E: compcol::Encoder> Sink for EncoderWriter<Inner, E> {
    fn close(self: Box<Self>) -> io::Result<()> {
        self.finish()?.close()
    }
}

fn compressed(inner: Inner, compression: Compression) -> Inner {
    use compcol::{bzip2::Bzip2, lzma::Lzma, xz::Xz, zstd::Zstd};
    match compression {
        Compression::None => inner,
        Compression::Gzip => Box::new(GzEncoder::new(inner, flate2::Compression::default())),
        Compression::Bzip2 => Box::new(EncoderWriter::new(inner, Bzip2::encoder())),
        Compression::Xz => Box::new(EncoderWriter::new(inner, Xz::encoder())),
        Compression::Zstd => Box::new(EncoderWriter::new(inner, Zstd::encoder())),
        Compression::Lzma => Box::new(EncoderWriter::new(inner, Lzma::encoder())),
    }
}

/// Something that goes into an archive.
enum Content<'a> {
    File(&'a mut dyn Read, u64),
    Folder,
    Symlink(&'a str),
}

struct About {
    mode: u32,
    time: i64,
}

trait Archive {
    fn add(&mut self, name: &str, about: &About, content: Content) -> Result;
}

struct Tar<W: Write>(Builder<W>);

impl<W: Write> Archive for Tar<W> {
    fn add(&mut self, name: &str, about: &About, content: Content) -> Result {
        let mut header = Header::new_gnu();
        header.set_mode(about.mode);
        header.set_mtime(about.time.max(0) as u64);
        header.set_uid(0);
        header.set_gid(0);
        header.set_size(0);
        match content {
            Content::File(data, size) => {
                header.set_entry_type(EntryType::Regular);
                header.set_size(size);
                self.0.append_data(&mut header, name, data)?;
            }
            Content::Folder => {
                header.set_entry_type(EntryType::Directory);
                self.0.append_data(&mut header, name, io::empty())?;
            }
            Content::Symlink(target) => {
                header.set_entry_type(EntryType::Symlink);
                // As it is: `append_link` takes it to pieces, and `C:/` would be `C:///`.
                // It does divide those that do not fit in the header, though.
                match header.set_link_name_literal(target) {
                    Ok(()) => self.0.append_data(&mut header, name, io::empty())?,
                    Err(_) => self.0.append_link(&mut header, name, target)?,
                }
            }
        }
        Ok(())
    }
}

struct Zip<'a, W: Write + Seek> {
    writer: ZipWriter<W>,
    /// The mode and the password.
    encryption: Option<(AesMode, &'a str)>,
}

impl<'a, W: Write + Seek> Zip<'a, W> {
    fn new(target: W, encryption: Option<(AesMode, &'a str)>) -> Self {
        Self {
            writer: ZipWriter::new(target),
            encryption,
        }
    }
}

impl<W: Write + Seek> Archive for Zip<'_, W> {
    fn add(&mut self, name: &str, about: &About, content: Content) -> Result {
        let [year, month, day, hour, minute, second] = time::local(about.time);
        let part = |number: u16| number as u8;
        let time = zip::DateTime::from_date_and_time(
            year,
            part(month),
            part(day),
            part(hour),
            part(minute),
            part(second),
        );
        let options: SimpleFileOptions = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(time.unwrap_or_default())
            .unix_permissions(about.mode);
        // A folder has nothing to hide, and its name is seen anyway.
        let secret = match self.encryption {
            Some((mode, password)) => options.with_aes_encryption(mode, password),
            None => options,
        };
        match content {
            Content::File(data, size) => {
                // With the numbers that fit in 32 bits, any program opens it.
                let options = secret.large_file(size > u32::MAX as u64 / 2);
                self.writer.start_file(name, options)?;
                io::copy(data, &mut self.writer)?;
            }
            Content::Folder => {
                let name = name.trim_end_matches('/');
                self.writer.add_directory(name, options)?;
            }
            Content::Symlink(target) => self.writer.add_symlink(name, target, secret)?,
        }
        Ok(())
    }
}

struct SevenZip<W: Write + Seek> {
    writer: sevenzip::Writer,
    target: W,
}

impl<W: Write + Seek> SevenZip<W> {
    fn new(mut target: W) -> Result<Self> {
        // What goes at the start is only known at the end.
        target.write_all(&[0; sevenzip::START])?;
        let writer = sevenzip::Writer::new();
        Ok(Self { writer, target })
    }

    fn finish(mut self) -> Result<W> {
        let target = &mut self.target;
        let mut put = |data: &[u8]| Ok::<_, Failure>(target.write_all(data)?);
        let start = self.writer.finish(&mut put)?;
        self.target.seek(SeekFrom::Start(0))?;
        self.target.write_all(&start)?;
        self.target.flush()?;
        Ok(self.target)
    }
}

impl<W: Write + Seek> Archive for SevenZip<W> {
    fn add(&mut self, name: &str, about: &About, content: Content) -> Result {
        // Those of Unix go in the upper half, as 7-Zip and the `tar` of Windows do.
        let (kind, attributes, is_folder) = match content {
            Content::File(..) => (0o100_000, 0x20, false),
            Content::Folder => (0o040_000, 0x10, true),
            Content::Symlink(_) => (0o120_000, 0x20, false),
        };
        let about = sevenzip::About {
            time: time::to_file_time(about.time),
            attributes: (kind | about.mode & 0o7777) << 16 | 0x8000 | attributes,
        };
        self.writer
            .start(name.trim_end_matches('/'), is_folder, about);
        let target = &mut self.target;
        let mut put = |data: &[u8]| Ok::<_, Failure>(target.write_all(data)?);
        match content {
            Content::File(data, _) => {
                let mut window = vec![0; 1 << 18];
                loop {
                    match data.read(&mut window)? {
                        0 => return Ok(()),
                        size => self.writer.write(&window[..size], &mut put)?,
                    }
                }
            }
            Content::Folder => Ok(()),
            Content::Symlink(to) => self.writer.write(to.as_bytes(), &mut put),
        }
    }
}

/// How a path is called inside: with `/` and, without `-P`, without the disk nor the first `/`.
fn inside(path: &str, absolute: bool) -> String {
    let path = path.replace('\\', "/");
    if absolute {
        return path;
    }
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let path = match path.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => &path[2..],
        _ => path,
    };
    let mut path = path.trim_start_matches('/');
    while let Some(rest) = path.strip_prefix("../") {
        path = rest.trim_start_matches('/');
    }
    if path == ".." {
        ".".to_owned()
    } else {
        path.to_owned()
    }
}

struct Walk<'a> {
    options: &'a Options,
    archive: &'a mut dyn Archive,
    /// The archive itself, which does not go inside.
    own: Option<PathBuf>,
    /// For `-u`: what is already there, with its time.
    there: Vec<(String, i64)>,
    is_right: bool,
}

impl Walk<'_> {
    fn one(&mut self, path: &Path, name: &str, metadata: &Metadata) -> Result {
        let time = metadata.modified().map_or(0, time::seconds);
        let is_older =
            |(old, when): &(String, i64)| old.trim_end_matches('/') == name && *when >= time;
        if self.options.mode == Mode::Update && self.there.iter().any(is_older) {
            return Ok(());
        }
        let is_program = path.extension().is_some_and(|end| {
            let end = end.to_string_lossy().to_lowercase();
            ["exe", "com", "bat", "cmd"].contains(&end.as_str())
        });
        let name = if name.is_empty() { "." } else { name };
        let mut about = About {
            mode: if is_program { 0o755 } else { 0o644 },
            time,
        };
        if self.options.verbose {
            eprintln!("a {name}");
        }
        if metadata.is_symlink() {
            about.mode = 0o777;
            let target = fs::read_link(path)?;
            let target = target
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('\\', "/");
            return self.archive.add(name, &about, Content::Symlink(&target));
        }
        if metadata.is_dir() {
            about.mode = 0o755;
            return self
                .archive
                .add(&format!("{name}/"), &about, Content::Folder);
        }
        let mut file = File::open(path)?;
        // The size goes before: if it changes meanwhile, it is cut or filled.
        let size = file.metadata()?.len();
        let mut data = (&mut file).chain(io::repeat(0)).take(size);
        self.archive
            .add(name, &about, Content::File(&mut data, size))
    }

    fn path(&mut self, path: &Path, name: &str, is_asked: bool) -> Result {
        if self.options.is_excluded(name) {
            return Ok(());
        }
        let metadata = match self.options.follows {
            true => fs::metadata(path),
            false => fs::symlink_metadata(path),
        };
        let metadata = match metadata {
            Ok(metadata) => metadata,
            Err(error) => {
                complain(&path.to_string_lossy(), ordenes::line::explain(&error));
                self.is_right = false;
                return Ok(());
            }
        };
        if metadata.is_file()
            && self.own.is_some()
            && metadata.len() < 1 << 40
            && path.file_name() == self.own.as_deref().and_then(Path::file_name)
            && fs::canonicalize(path).ok() == self.own
        {
            complain(name, "Can't add archive to itself");
            return Ok(());
        }
        match self.one(path, name, &metadata) {
            Ok(()) => {}
            // The archive is left half done: it cannot go on.
            Err(failure) if metadata.is_file() && File::open(path).is_ok() => return Err(failure),
            Err(Failure(problem)) => {
                complain(&path.to_string_lossy(), problem);
                self.is_right = false;
                return Ok(());
            }
        }
        if !metadata.is_dir() || !self.options.recurses {
            return Ok(());
        }
        let children = match ordenes::words::children(&path.to_string_lossy()) {
            Ok(children) => children,
            Err(error) => {
                complain(&path.to_string_lossy(), ordenes::line::explain(&error));
                self.is_right = false;
                return Ok(());
            }
        };
        _ = is_asked;
        for child in children {
            let file = child.file_name().to_string_lossy().into_owned();
            let name = if name.is_empty() {
                file.clone()
            } else {
                format!("{name}/{file}")
            };
            self.path(&child.path(), &name, false)?;
        }
        Ok(())
    }

    /// `@archive`: what another one has inside.
    fn other(&mut self, path: &str) -> Result {
        let Self {
            options,
            archive,
            is_right,
            ..
        } = self;
        read::read(path, &options.passphrase, true, &mut |item, data| {
            if options.is_excluded(&item.name) {
                return Ok(());
            }
            let about = About {
                mode: item.mode,
                time: item.time,
            };
            let content = match &item.kind {
                read::Kind::File => Content::File(data, item.size),
                read::Kind::Folder => Content::Folder,
                read::Kind::Symlink(target) => Content::Symlink(target),
                _ => {
                    complain(&item.name, "Can't copy this kind of file");
                    *is_right = false;
                    return Ok(());
                }
            };
            archive.add(&item.name, &about, content)
        })
    }

    fn all(&mut self) -> Result<bool> {
        let mut folder = PathBuf::new();
        let options = self.options;
        if !options
            .steps
            .iter()
            .any(|step| matches!(step, Step::Name(_)))
        {
            return Err(Failure("no files or directories specified".into()));
        }
        for step in &options.steps {
            let name = match step {
                Step::Folder(path) => {
                    folder.push(path);
                    if !folder.is_dir() {
                        return Err(Failure(format!("could not chdir to '{path}'")));
                    }
                    continue;
                }
                Step::Name(name) => name,
            };
            if let Some(archive) = name.strip_prefix('@') {
                self.other(&folder.join(archive).to_string_lossy())?;
                continue;
            }
            if !ordenes::words::has_wildcards(name) {
                let path = folder.join(name);
                let name = inside(name.trim_end_matches(['/', '\\']), options.absolute);
                self.path(&path, &name, true)?;
                continue;
            }
            let found = ordenes::words::expand(&folder.join(name).to_string_lossy());
            if found.is_empty() {
                complain(name, "Cannot stat: No such file or directory");
                self.is_right = false;
            }
            for path in found {
                let name = path
                    .strip_prefix(&folder)
                    .unwrap_or(&path)
                    .to_string_lossy();
                let name = inside(&name, options.absolute);
                self.path(&path, &name, true)?;
            }
        }
        Ok(self.is_right)
    }
}

/// Adds everything. `true` if nothing went wrong.
fn fill(options: &Options, archive: &mut dyn Archive, there: Vec<(String, i64)>) -> Result<bool> {
    let own = fs::canonicalize(&options.archive).ok();
    Walk {
        options,
        archive,
        own,
        there,
        is_right: true,
    }
    .all()
}

pub fn create(options: &Options) -> Result<bool> {
    let is_output = options.archive == "-";
    if is_output && io::stdout().is_terminal() {
        return Err(Failure(
            "Refusing to write archive to the console: use -f <filename>".into(),
        ));
    }
    let open = || {
        File::create(&options.archive).map_err(|error| {
            let error = ordenes::line::explain(&error);
            Failure(format!("Failed to open '{}': {error}", options.archive))
        })
    };
    if options.format == Format::Zip {
        if options.compression != Compression::None {
            return Err(Failure("A zip archive cannot be compressed again".into()));
        }
        let encryption = match options.encryption {
            Some(mode) => Some((mode, options.passphrase.get_new()?)),
            None => None,
        };
        if !is_output {
            let mut zip = Zip::new(BufWriter::new(open()?), encryption);
            let is_right = fill(options, &mut zip, Vec::new())?;
            zip.writer.finish()?.flush()?;
            return Ok(is_right);
        }
        // It has to go back to write the sizes.
        let mut zip = Zip::new(Cursor::new(Vec::new()), encryption);
        let is_right = fill(options, &mut zip, Vec::new())?;
        io::stdout().write_all(&zip.writer.finish()?.into_inner())?;
        return Ok(is_right);
    }
    if options.format == Format::SevenZip {
        if options.compression != Compression::None {
            return Err(Failure("A 7z archive cannot be compressed again".into()));
        }
        if !is_output {
            let mut seven = SevenZip::new(BufWriter::with_capacity(1 << 18, open()?))?;
            let is_right = fill(options, &mut seven, Vec::new())?;
            seven.finish()?;
            return Ok(is_right);
        }
        let mut seven = SevenZip::new(Cursor::new(Vec::new()))?;
        let is_right = fill(options, &mut seven, Vec::new())?;
        io::stdout().write_all(&seven.finish()?.into_inner())?;
        return Ok(is_right);
    }
    let file: Inner = match is_output {
        true => Box::new(BufWriter::with_capacity(1 << 18, io::stdout())),
        false => Box::new(BufWriter::with_capacity(1 << 18, open()?)),
    };
    let mut builder = Builder::new(compressed(file, options.compression));
    builder.preserve_absolute(options.absolute);
    let mut tar = Tar(builder);
    let is_right = fill(options, &mut tar, Vec::new())?;
    tar.0.into_inner()?.close()?;
    Ok(is_right)
}

pub fn append(options: &Options) -> Result<bool> {
    if options.archive == "-" || options.compression != Compression::None {
        return Err(Failure(
            "Cannot append to a compressed archive or to the standard output".into(),
        ));
    }
    let (end, there) = match Path::new(&options.archive).exists() {
        true => extract::end_of(&options.archive)?,
        false => (0, Vec::new()),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&options.archive)?;
    file.seek(SeekFrom::Start(end))?;
    let mut builder = Builder::new(BufWriter::with_capacity(1 << 18, file));
    builder.preserve_absolute(options.absolute);
    let mut tar = Tar(builder);
    let is_right = fill(options, &mut tar, there)?;
    let mut file = tar
        .0
        .into_inner()?
        .into_inner()
        .map_err(|error| error.into_error())?;
    let end = file.stream_position()?;
    file.set_len(end)?;
    Ok(is_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_inside() {
        assert_eq!(inside(r"C:\a\b", false), "a/b");
        assert_eq!(inside(r"..\..\a", false), "a");
        assert_eq!(inside(r"C:\a", true), "C:/a");
        assert_eq!(inside("./a", false), "./a");
    }
}
