//! `gzip`, `bzip2` and `xz`, with their programs to undo what they do.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use compcol::Algorithm;
use compcol::io::{DecoderReader, EncoderWriter};
use compcol::{bzip2::Bzip2, xz::Xz};
use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;

use crate::args::{self, Known, Parsed, Takes};

const OPTIONS: &[Known] = &[
    ('c', "stdout", Takes::Nothing),
    ('c', "to-stdout", Takes::Nothing),
    ('d', "decompress", Takes::Nothing),
    ('d', "uncompress", Takes::Nothing),
    ('z', "compress", Takes::Nothing),
    ('f', "force", Takes::Nothing),
    ('k', "keep", Takes::Nothing),
    ('l', "list", Takes::Nothing),
    ('n', "no-name", Takes::Nothing),
    ('N', "name", Takes::Nothing),
    ('q', "quiet", Takes::Nothing),
    ('r', "recursive", Takes::Nothing),
    ('S', "suffix", Takes::Value),
    ('t', "test", Takes::Nothing),
    ('T', "threads", Takes::Value),
    ('v', "verbose", Takes::Nothing),
    ('e', "extreme", Takes::Nothing),
    ('h', "help", Takes::Nothing),
    ('1', "fast", Takes::Nothing),
    ('2', "level-2", Takes::Nothing),
    ('3', "level-3", Takes::Nothing),
    ('4', "level-4", Takes::Nothing),
    ('5', "level-5", Takes::Nothing),
    ('6', "level-6", Takes::Nothing),
    ('7', "level-7", Takes::Nothing),
    ('8', "level-8", Takes::Nothing),
    ('9', "best", Takes::Nothing),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Gzip,
    Bzip2,
    Xz,
}

impl Format {
    /// The endings, and what is left without them.
    fn endings(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Gzip => &[(".gz", ""), (".tgz", ".tar"), (".Z", ""), ("-gz", "")],
            Self::Bzip2 => &[
                (".bz2", ""),
                (".tbz2", ".tar"),
                (".tbz", ".tar"),
                (".bz", ""),
            ],
            Self::Xz => &[(".xz", ""), (".txz", ".tar")],
        }
    }

    fn mark(self) -> &'static [u8] {
        match self {
            Self::Gzip => &[0x1F, 0x8B],
            Self::Bzip2 => b"BZh",
            Self::Xz => &[0xFD, b'7', b'z', b'X', b'Z', 0],
        }
    }
}

struct Task {
    name: String,
    format: Format,
    /// To undo it, and not to do it.
    is_back: bool,
    options: Parsed,
    suffix: String,
    level: u32,
}

pub fn main(name: &str, args: Vec<String>) -> i32 {
    let options = match args::parse(OPTIONS, args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{name}: {error}");
            return 1;
        }
    };
    if options.has('h') {
        crate::say(&format!(
            "Usage: {name} [option ...] [file ...]\n\
             \x20 -c, --stdout      write it to the output and keep the files\n\
             \x20 -d, --decompress  undo it\n\
             \x20 -f, --force       write over other files\n\
             \x20 -k, --keep        keep the files\n\
             \x20 -r, --recursive   those of the folders too\n\
             \x20 -t, --test        only check them\n\
             \x20 -v, --verbose     say what is done\n\
             \x20 -1 ... -9         from the fastest to the smallest\n"
        ));
        return 0;
    }
    let format = match name {
        "bzip2" | "bunzip2" | "bzcat" => Format::Bzip2,
        "xz" | "unxz" | "xzcat" => Format::Xz,
        _ => Format::Gzip,
    };
    let is_back = name.contains("un") || name.ends_with("cat");
    let is_back = match options
        .options
        .iter()
        .rev()
        .find(|(option, _)| "dzt".contains(*option))
    {
        Some((option, _)) => *option != 'z',
        None => is_back,
    };
    let level = options
        .options
        .iter()
        .rev()
        .find_map(|(option, _)| option.to_digit(10));
    let task = Task {
        name: name.into(),
        format,
        is_back,
        suffix: options.value('S').unwrap_or(format.endings()[0].0).into(),
        level: level.unwrap_or(6),
        options,
    };
    let to_output = task.options.has('c') || name.ends_with("cat");
    let mut names = task.options.operands.clone();
    if names.is_empty() {
        names.push("-".into());
    }
    let mut code = 0;
    for name in &names {
        let result = match name.as_str() {
            "-" => task.input(),
            _ => task.file(&crate::path(name), to_output),
        };
        if let Err(error) = result {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return 1;
            }
            let shown = if name == "-" { "stdin" } else { name };
            eprintln!("{}: {shown}: {}", task.name, crate::reason(&error));
            code = 1;
        }
    }
    code
}

impl Task {
    fn input(&self) -> io::Result<()> {
        if !self.is_back && io::stdout().is_terminal() && !self.options.has('f') {
            return Err(io::Error::other(
                "compressed data not written to a terminal",
            ));
        }
        self.pass(Box::new(io::stdin()), crate::output())
    }

    /// From one to the other.
    fn pass(&self, input: Box<dyn Read>, output: Box<dyn Write>) -> io::Result<()> {
        let mut input = BufReader::with_capacity(1 << 16, input);
        let mut output = BufWriter::with_capacity(1 << 16, output);
        if self.is_back {
            if self.options.has('t') {
                return io::copy(&mut self.undo(input)?, &mut io::sink()).map(drop);
            }
            let mut input = self.undo(input)?;
            io::copy(&mut input, &mut output)?;
        } else {
            match self.format {
                Format::Gzip => {
                    let mut encoder = GzEncoder::new(&mut output, Compression::new(self.level));
                    io::copy(&mut input, &mut encoder)?;
                    encoder.finish()?;
                }
                Format::Bzip2 => {
                    let mut encoder = EncoderWriter::new(&mut output, Bzip2::encoder());
                    io::copy(&mut input, &mut encoder)?;
                    encoder.finish()?;
                }
                Format::Xz => {
                    let mut encoder = EncoderWriter::new(&mut output, Xz::encoder());
                    io::copy(&mut input, &mut encoder)?;
                    encoder.finish()?;
                }
            }
        }
        output.flush()
    }

    fn undo(&self, mut input: BufReader<Box<dyn Read>>) -> io::Result<Box<dyn Read>> {
        let start = input.fill_buf()?;
        if !start.starts_with(self.format.mark()) {
            // `zcat -f` writes the ones that are not compressed as they are.
            if self.options.has('f') && !self.options.has('t') {
                return Ok(Box::new(input));
            }
            return Err(io::Error::other(match start {
                [] => "unexpected end of file",
                _ => "not in the format of this program",
            }));
        }
        Ok(match self.format {
            Format::Gzip => Box::new(MultiGzDecoder::new(input)),
            Format::Bzip2 => Box::new(DecoderReader::new(input, Bzip2::decoder())),
            Format::Xz => Box::new(DecoderReader::new(input, Xz::decoder())),
        })
    }

    fn file(&self, path: &Path, to_output: bool) -> io::Result<()> {
        if path.is_dir() {
            if !self.options.has('r') {
                return Err(io::Error::other("is a directory -- ignored"));
            }
            for entry in fs::read_dir(path)? {
                let inner = entry?.path();
                if inner.is_file() && self.target(&inner).is_err() {
                    continue;
                }
                self.file(&inner, to_output)?;
            }
            return Ok(());
        }
        // `zcat x` also finds `x.gz`.
        let mut path = path.to_owned();
        if self.is_back && !path.exists() {
            let mut longer = path.clone().into_os_string();
            longer.push(&self.suffix);
            if Path::new(&longer).exists() {
                path = longer.into();
            }
        }
        let input = File::open(&path)?;
        if self.options.has('l') {
            return self.list(&path, input);
        }
        if to_output || self.options.has('t') {
            self.pass(Box::new(input), crate::output())?;
            if self.options.has('v') {
                eprintln!("{}:\t OK", path.display());
            }
            return Ok(());
        }
        let target = self.target(&path)?;
        if target.exists() && !self.options.has('f') {
            return Err(io::Error::other(format!(
                "{} already exists",
                target.display()
            )));
        }
        let data = input.metadata()?;
        let result = File::create(&target)
            .and_then(|output| self.pass(Box::new(input), Box::new(output)))
            .and_then(|()| {
                File::options()
                    .write(true)
                    .open(&target)?
                    .set_modified(data.modified()?)
            });
        if let Err(error) = result {
            let _ = fs::remove_file(&target);
            return Err(error);
        }
        if self.options.has('v') {
            eprintln!("{}:\t replaced with {}", path.display(), target.display());
        }
        if self.options.has('k') {
            Ok(())
        } else {
            fs::remove_file(&path)
        }
    }

    fn target(&self, path: &Path) -> io::Result<PathBuf> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let own = [(self.suffix.as_str(), "")];
        let endings = own.iter().chain(self.format.endings());
        let shorter = endings.into_iter().find_map(|(ending, new)| {
            Some(format!("{}{new}", name.strip_suffix(ending)?)).filter(|name| !name.is_empty())
        });
        match (self.is_back, shorter) {
            (true, Some(shorter)) => Ok(path.with_file_name(shorter)),
            (true, None) => Err(io::Error::other("unknown suffix -- ignored")),
            (false, Some(_)) if !self.options.has('f') => Err(io::Error::other(format!(
                "already has {} suffix -- unchanged",
                self.suffix
            ))),
            (false, _) => Ok(path.with_file_name(format!("{name}{}", self.suffix))),
        }
    }

    fn list(&self, path: &Path, input: File) -> io::Result<()> {
        let small = input.metadata()?.len();
        let whole = io::copy(
            &mut self.undo(BufReader::new(Box::new(input)))?,
            &mut io::sink(),
        )?;
        let saved = if whole == 0 {
            0.0
        } else {
            100.0 - small as f64 * 100.0 / whole as f64
        };
        let name = self.target(path).unwrap_or_else(|_| path.to_owned());
        crate::say(&format!(
            "         compressed        uncompressed  ratio uncompressed_name\n\
             {small:19} {whole:19} {saved:5.1}% {}\n",
            name.display()
        ));
        Ok(())
    }
}
