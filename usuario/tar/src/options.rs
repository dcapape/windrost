//! The command line: the letters can go together, with `-` or, in the first word, without it.

use crate::passphrase::Passphrase;
use crate::{Failure, Result, USAGE};
use zip::AesMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Create,
    Append,
    Update,
    List,
    Extract,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Compression {
    #[default]
    None,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Lzma,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Tar,
    Zip,
    SevenZip,
}

/// What comes after the options, in order: `-C` changes the folder of the names that follow.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    Folder(String),
    Name(String),
}

#[derive(Debug)]
pub struct Options {
    pub mode: Mode,
    /// `-` is the input or the output.
    pub archive: String,
    pub compression: Compression,
    pub format: Format,
    pub steps: Vec<Step>,
    pub excluded: Vec<String>,
    pub stripped: usize,
    pub verbose: bool,
    pub keeps_old: bool,
    pub keeps_time: bool,
    pub to_output: bool,
    pub absolute: bool,
    pub recurses: bool,
    pub follows: bool,
    pub passphrase: Passphrase,
    /// How what goes into a new zip is encrypted.
    pub encryption: Option<AesMode>,
}

/// The letters that take a value, and which ones they are among the long names.
const WITH_VALUE: &str = "bCfTX";

/// The long names, each with its letter. The ones with no equivalent have one of our own.
const LONG: &[(&str, char)] = &[
    ("absolute-paths", 'P'),
    ("append", 'r'),
    ("auto-compress", 'a'),
    ("bzip", 'j'),
    ("bzip2", 'j'),
    ("cd", 'C'),
    ("create", 'c'),
    ("dereference", 'L'),
    ("directory", 'C'),
    ("exclude", '1'),
    ("exclude-from", 'X'),
    ("extract", 'x'),
    ("file", 'f'),
    ("files-from", 'T'),
    ("format", '2'),
    ("get", 'x'),
    ("gunzip", 'z'),
    ("gzip", 'z'),
    ("keep-old-files", 'k'),
    ("list", 't'),
    ("lzma", '3'),
    ("modification-time", 'm'),
    ("no-recursion", 'n'),
    ("options", '6'),
    ("passphrase", '7'),
    ("preserve-permissions", 'p'),
    ("strip-components", '4'),
    ("to-stdout", 'O'),
    ("ungzip", 'z'),
    ("update", 'u'),
    ("verbose", 'v'),
    ("xz", 'J'),
    ("zstd", '5'),
];
const LONG_WITH_VALUE: &str = "12467";

/// The ones that make no difference here: owners, permissions and the like are not kept.
const IGNORED: [&str; 14] = [
    "force-local",
    "no-acls",
    "no-fflags",
    "no-mac-metadata",
    "no-same-owner",
    "no-same-permissions",
    "no-xattrs",
    "numeric-owner",
    "null",
    "same-owner",
    "same-permissions",
    "totals",
    "unlink",
    "unlink-first",
];

struct Parser {
    options: Options,
    mode: Option<Mode>,
    by_name: bool,
    format: Option<Format>,
}

impl Parser {
    fn mode(&mut self, mode: Mode) -> Result {
        if self.mode.is_some_and(|other| other != mode) {
            return Err(Failure(
                "Can't specify more than one of -c, -r, -t, -u and -x".into(),
            ));
        }
        self.mode = Some(mode);
        Ok(())
    }

    fn set(&mut self, letter: char, value: String) -> Result {
        let options = &mut self.options;
        match letter {
            'c' => self.mode(Mode::Create)?,
            'r' => self.mode(Mode::Append)?,
            'u' => self.mode(Mode::Update)?,
            't' => self.mode(Mode::List)?,
            'x' => self.mode(Mode::Extract)?,
            'f' => options.archive = value,
            'C' => options.steps.push(Step::Folder(value)),
            'T' => options
                .steps
                .extend(lines(&value)?.into_iter().map(Step::Name)),
            'X' => options.excluded.extend(lines(&value)?),
            '1' => options.excluded.push(value),
            '4' => {
                let bad = |_| Failure(format!("Invalid argument to --strip-components: {value}"));
                options.stripped = value.parse().map_err(bad)?;
            }
            '2' => {
                self.format = Some(match value.to_lowercase().as_str() {
                    "zip" => Format::Zip,
                    "7zip" => Format::SevenZip,
                    "ustar" | "pax" | "paxr" | "posix" | "gnutar" | "gnu" => Format::Tar,
                    _ => return Err(Failure(format!("Can't use format {value}"))),
                });
            }
            '6' => {
                for option in value.split(',') {
                    options.encryption = Some(match option {
                        "zip:encryption" | "zip:encryption=aes256" => AesMode::Aes256,
                        "zip:encryption=aes128" => AesMode::Aes128,
                        // The old one is broken in minutes.
                        _ => return Err(Failure(format!("Unsupported option: {option}"))),
                    });
                }
            }
            '7' if value.is_empty() => {
                return Err(Failure("Empty passphrase is not permitted".into()));
            }
            '7' => options.passphrase.set(value),
            'z' => options.compression = Compression::Gzip,
            'j' | 'y' => options.compression = Compression::Bzip2,
            'J' => options.compression = Compression::Xz,
            '3' => options.compression = Compression::Lzma,
            '5' => options.compression = Compression::Zstd,
            'a' => self.by_name = true,
            'v' => options.verbose = true,
            'k' => options.keeps_old = true,
            'm' => options.keeps_time = false,
            'O' => options.to_output = true,
            'P' => options.absolute = true,
            'n' => options.recurses = false,
            'L' | 'h' | 'H' => options.follows = true,
            // The size of the blocks, the permissions, the owners and to remove before writing,
            // which is always done.
            'b' | 'B' | 'o' | 'p' | 'S' | 'U' | 'l' => {}
            _ => {
                return Err(Failure(format!(
                    "Option -{letter} is not supported\n{USAGE}"
                )));
            }
        }
        Ok(())
    }
}

/// The names of a file, one in each line.
fn lines(path: &str) -> Result<Vec<String>> {
    let text = match path {
        "-" => std::io::read_to_string(std::io::stdin())?,
        _ => std::fs::read_to_string(path)
            .map_err(|error| Failure(format!("{path}: {}", ordenes::line::explain(&error))))?,
    };
    Ok(text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// What the name of an archive says of what it has inside.
fn by_name(archive: &str) -> (Format, Compression) {
    let name = archive.to_lowercase();
    let ends = |all: &[&str]| all.iter().any(|end| name.ends_with(end));
    let compression = match () {
        _ if ends(&[".zip", ".jar", ".cbz"]) => return (Format::Zip, Compression::None),
        _ if ends(&[".7z"]) => return (Format::SevenZip, Compression::None),
        _ if ends(&[".gz", ".tgz", ".taz"]) => Compression::Gzip,
        _ if ends(&[".bz2", ".tbz", ".tbz2", ".tb2"]) => Compression::Bzip2,
        _ if ends(&[".xz", ".txz"]) => Compression::Xz,
        _ if ends(&[".zst", ".tzst"]) => Compression::Zstd,
        _ if ends(&[".lzma", ".tlz"]) => Compression::Lzma,
        _ => Compression::None,
    };
    (Format::Tar, compression)
}

impl Options {
    pub fn parse(arguments: &[String]) -> Result<Self> {
        let mut parser = Parser {
            options: Self {
                mode: Mode::List,
                archive: "-".into(),
                compression: Compression::None,
                format: Format::Tar,
                steps: Vec::new(),
                excluded: Vec::new(),
                stripped: 0,
                verbose: false,
                keeps_old: false,
                keeps_time: true,
                to_output: false,
                absolute: false,
                recurses: true,
                follows: false,
                passphrase: Passphrase::default(),
                encryption: None,
            },
            mode: None,
            by_name: false,
            format: None,
        };
        let mut arguments = arguments.iter().enumerate();
        let mut only_names = false;
        while let Some((index, argument)) = arguments.next() {
            let missing =
                |name: &str| Failure(format!("Option {name} requires an argument\n{USAGE}"));
            if only_names || argument == "-" || index > 0 && !argument.starts_with('-') {
                parser.options.steps.push(Step::Name(argument.clone()));
            } else if argument == "--" {
                only_names = true;
            } else if let Some(long) = argument.strip_prefix("--") {
                let (name, value) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_owned())),
                    None => (long, None),
                };
                if IGNORED.contains(&name) {
                    continue;
                }
                let Some(&(_, letter)) = LONG.iter().find(|(long, _)| *long == name) else {
                    return Err(Failure(format!(
                        "Option --{name} is not supported\n{USAGE}"
                    )));
                };
                let value = match value {
                    Some(value) => value,
                    None if WITH_VALUE.contains(letter) || LONG_WITH_VALUE.contains(letter) => {
                        let next = arguments.next().ok_or_else(|| missing(argument))?;
                        next.1.clone()
                    }
                    None => String::new(),
                };
                parser.set(letter, value)?;
            } else {
                // In `tar xfC a.tar folder`, the values come after all the letters.
                let is_old = !argument.starts_with('-');
                let letters = argument.trim_start_matches('-');
                for (at, letter) in letters.char_indices() {
                    if !letter.is_ascii_alphabetic() {
                        return Err(Failure(format!(
                            "Option -{letter} is not supported\n{USAGE}"
                        )));
                    }
                    if !WITH_VALUE.contains(letter) {
                        parser.set(letter, String::new())?;
                        continue;
                    }
                    let rest = &letters[at + 1..];
                    let is_joined = !is_old && !rest.is_empty();
                    let value = match is_joined {
                        true => rest.to_owned(),
                        false => {
                            let next = arguments.next();
                            next.ok_or_else(|| missing(&format!("-{letter}")))?
                                .1
                                .clone()
                        }
                    };
                    parser.set(letter, value)?;
                    if is_joined {
                        break;
                    }
                }
            }
        }
        let Some(mode) = parser.mode else {
            return Err(Failure(format!(
                "Must specify one of -c, -r, -t, -u, -x\n{USAGE}"
            )));
        };
        let mut options = parser.options;
        options.mode = mode;
        if parser.by_name {
            let (format, compression) = by_name(&options.archive);
            options.format = format;
            if options.compression == Compression::None {
                options.compression = compression;
            }
        }
        options.format = parser.format.unwrap_or(options.format);
        if !matches!(options.mode, Mode::List | Mode::Extract) {
            options.check_encryption()?;
        }
        Ok(options)
    }

    /// Better to refuse than to leave without encryption what was asked with it.
    fn check_encryption(&self) -> Result {
        if self.encryption.is_some() && self.format != Format::Zip {
            return Err(Failure("Only a new zip archive can be encrypted".into()));
        }
        let is_archive = |step: &Step| matches!(step, Step::Name(name) if name.starts_with('@'));
        let has_use = self.encryption.is_some() || self.steps.iter().any(is_archive);
        if self.passphrase.given().is_some() && !has_use {
            return Err(Failure(
                "To encrypt a new zip archive, --passphrase needs --options zip:encryption".into(),
            ));
        }
        Ok(())
    }

    pub fn is_excluded(&self, name: &str) -> bool {
        self.excluded
            .iter()
            .any(|pattern| crate::pattern::excludes(pattern, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Options {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        Options::parse(&words).ok().expect("it is well written")
    }

    #[test]
    fn letters_together() {
        let options = parse("-xzvfa.tgz -C out b");
        assert_eq!(
            (options.mode, options.archive.as_str()),
            (Mode::Extract, "a.tgz")
        );
        assert!(options.verbose);
        assert_eq!(
            options.steps,
            [Step::Folder("out".into()), Step::Name("b".into())]
        );
        let options = parse("xfC a.tar out b");
        assert_eq!(options.archive, "a.tar");
        assert_eq!(
            options.steps,
            [Step::Folder("out".into()), Step::Name("b".into())]
        );
    }

    #[test]
    fn format_by_name() {
        let options = parse("-a -cf b.ZIP x");
        assert_eq!(options.format, Format::Zip);
        let options = parse("-caf b.tar.zst x");
        assert_eq!(
            (options.format, options.compression),
            (Format::Tar, Compression::Zstd)
        );
        assert_eq!(parse("-acf b.7z x").format, Format::SevenZip);
        assert_eq!(parse("-c --format 7zip x").format, Format::SevenZip);
        assert_eq!(parse("-cf b.zip x").format, Format::Tar);
        assert_eq!(parse("-c --format=zip -f - x").format, Format::Zip);
    }

    #[test]
    fn long_names() {
        let options = parse("--extract --file=a.tar --strip-components 2 --exclude *.o --null");
        assert_eq!((options.stripped, options.mode), (2, Mode::Extract));
        assert_eq!(options.excluded, ["*.o"]);
        assert!(Options::parse(&["-f".into(), "a".into()]).is_err());
        assert!(Options::parse(&["-cx".into()]).is_err());
        assert!(Options::parse(&["-xf".into()]).is_err());
    }

    #[test]
    fn passwords() {
        let options = parse("-xf a.7z --passphrase x,y");
        assert_eq!(options.passphrase.given(), Some("x,y"));
        let options = parse("-acf a.zip --options zip:encryption --passphrase=x b");
        assert_eq!(options.encryption, Some(AesMode::Aes256));
        let is_wrong = |line: &str| {
            let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
            Options::parse(&words).is_err()
        };
        assert!(!is_wrong("-acf a.zip --passphrase x @b.7z"));
        for line in [
            "-acf a.zip --passphrase x b",
            "-acf a.7z --options zip:encryption --passphrase x b",
            "-acf a.zip --options zip:encryption=zipcrypt b",
            "-xf a.zip --passphrase=",
        ] {
            assert!(is_wrong(line), "{line}");
        }
    }
}
