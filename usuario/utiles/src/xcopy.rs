//! `xcopy`: copies files and whole folders.

use crate::{attributes, forfiles};
use ordenes::line::{Line, Output, explain};
use ordenes::words::{self, children, full, has_wildcards, matches, name, split};
use ordenes::{Failure, Result, ask_letter, failure};
use std::fs::{self, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const SWITCHES: [&str; 32] = [
    "a", "m", "d:", "p", "s", "e", "v", "w", "c", "i", "-i", "q", "f", "l", "g", "h", "r", "t",
    "u", "k", "n", "o", "x", "y", "-y", "z", "b", "j", "exclude:", "compress", "noclone", "sparse",
];

struct Copy {
    line: Line,
    /// With `/d`: a day, or that the target is older.
    since: Option<Option<i64>>,
    exclude: Vec<String>,
    replace_all: bool,
    pattern: String,
    count: usize,
    output: Output,
}

fn fatal(text: impl std::fmt::Display) -> Failure {
    failure(4, text)
}

impl Copy {
    fn is_excluded(&self, path: &Path, is_folder: bool) -> bool {
        if self.exclude.is_empty() {
            return false;
        }
        let mut path = full(&path.to_string_lossy()).to_lowercase();
        if is_folder {
            path.push('\\');
        }
        self.exclude.iter().any(|text| path.contains(text))
    }

    fn wants(&self, data: &Metadata, target: &Path) -> bool {
        let old = fs::metadata(target).ok();
        let own = data.file_attributes();
        let hidden = attributes::HIDDEN | attributes::SYSTEM;
        if own & hidden != 0 && !self.line.has("h")
            || own & attributes::ARCHIVE == 0 && (self.line.has("a") || self.line.has("m"))
            || old.is_none() && self.line.has("u")
        {
            return false;
        }
        match self.since {
            Some(Some(day)) => data.last_write_time() as i64 / (86_400 * 10_000_000) >= day,
            Some(None) => old.is_none_or(|old| data.last_write_time() > old.last_write_time()),
            None => true,
        }
    }

    /// Asks what has to be asked before copying a file.
    fn allows(&mut self, source: &Path, target: &Path) -> bool {
        let exists = target.exists();
        if self.line.has("p") {
            let question = match exists {
                true => format!("Overwrite {} (Yes/No/All)? ", target.display()),
                false => format!("{} (Y/N)? ", source.display()),
            };
            return matches!(ask_letter(&question), 'S' | 'A');
        }
        if !exists || self.replace_all {
            return true;
        }
        loop {
            match ask_letter(&format!("Overwrite {} (Yes/No/All)? ", target.display())) {
                'S' => return true,
                'A' => {
                    self.replace_all = true;
                    return true;
                }
                'N' => return false,
                _ => {}
            }
        }
    }

    fn file(&mut self, source: &Path, target: &Path) -> Result {
        let explained = |error: std::io::Error| explain(&error);
        let data = fs::metadata(source).map_err(explained)?;
        if !self.wants(&data, target) || !self.line.has("l") && !self.allows(source, target) {
            return Ok(());
        }
        if self.line.has("f") {
            let shown = |path: &Path| full(&path.to_string_lossy());
            self.output
                .line(&format!("{} -> {}", shown(source), shown(target)));
        } else if !self.line.has("q") {
            self.output.line(&source.display().to_string());
        }
        if self.line.has("l") {
            self.count += 1;
            return Ok(());
        }
        if fs::canonicalize(source)
            .ok()
            .is_some_and(|one| fs::canonicalize(target).is_ok_and(|other| one == other))
        {
            return Err(fatal("File cannot be copied onto itself"));
        }
        if let Ok(old) = fs::metadata(target) {
            let old = old.file_attributes();
            let blocked = attributes::READ_ONLY | attributes::HIDDEN | attributes::SYSTEM;
            if old & blocked != 0 && (old & attributes::READ_ONLY == 0 || self.line.has("r")) {
                attributes::set(target, old & !blocked).map_err(explained)?;
            }
        }
        if !words::is_null(target) {
            fs::copy(source, target).map_err(explained)?;
            // Only with `/k` does it stay read-only.
            let own = data.file_attributes();
            if own & attributes::READ_ONLY != 0 && !self.line.has("k") {
                attributes::set(target, own & !attributes::READ_ONLY).map_err(explained)?;
            }
        }
        if self.line.has("m") {
            let own = data.file_attributes();
            attributes::set(source, own & !attributes::ARCHIVE).map_err(explained)?;
        }
        self.count += 1;
        Ok(())
    }

    /// Copies what there is in a folder. The target is only created when there is something to put
    /// in it, except with `/e`.
    fn folder(&mut self, source: &Path, target: &Path) -> Result {
        let entries = children(&source.to_string_lossy()).map_err(|error| explain(&error))?;
        let is_folder = |entry: &fs::DirEntry| entry.path().is_dir();
        let (folders, files): (Vec<_>, Vec<_>) = entries.into_iter().partition(is_folder);
        let mut is_ready = false;
        let only_shown = self.line.has("l");
        for file in files {
            let path = source.join(file.file_name());
            if self.line.has("t")
                || !matches(&self.pattern, &name(&path))
                || self.is_excluded(&path, false)
            {
                continue;
            }
            let to = target.join(file.file_name());
            if !is_ready && !only_shown && !self.line.has("u") {
                let wanted = file.metadata().is_ok_and(|data| self.wants(&data, &to));
                if wanted {
                    fs::create_dir_all(target).map_err(|error| fatal(explain(&error)))?;
                    is_ready = true;
                }
            }
            if let Err(error) = self.file(&path, &to) {
                if !self.line.has("c") || error.code == 4 {
                    return Err(fatal(error.text));
                }
                self.output.line(&error.text);
            }
        }
        if !self.line.has("s") && !self.line.has("e") {
            return Ok(());
        }
        for folder in folders {
            let path = source.join(folder.file_name());
            let hidden = attributes::HIDDEN | attributes::SYSTEM;
            let own = folder.metadata().map_or(0, |data| data.file_attributes());
            if self.is_excluded(&path, true) || own & hidden != 0 && !self.line.has("h") {
                continue;
            }
            let to = target.join(folder.file_name());
            if (self.line.has("e") || self.line.has("t") && has_folders_or_files(&path))
                && !only_shown
                && !self.line.has("u")
            {
                fs::create_dir_all(&to).map_err(|error| fatal(explain(&error)))?;
            }
            self.folder(&path, &to)?;
        }
        Ok(())
    }
}

fn has_folders_or_files(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

/// Whether the target is a folder, asking if there is no way to know.
fn is_folder(target: &str, line: &Line, is_many: bool) -> bool {
    if Path::new(target).is_dir() || target.ends_with('\\') || target.ends_with(':') {
        return true;
    }
    if Path::new(target).is_file() {
        return false;
    }
    if is_many && line.has("i") {
        return true;
    }
    if line.has("-i") {
        return false;
    }
    loop {
        let question = format!(
            "Does {target} specify a file name\r\nor directory name on the target\r\n(F = file, D = \
             directory)? "
        );
        match ask_letter(&question) {
            'F' => return false,
            'D' => return true,
            // There is nobody to answer.
            'N' => return is_many,
            _ => {}
        }
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let line = Line::parse(arguments, &SWITCHES, false, |argument| {
        fatal(format!("Invalid switch - {argument}\r\n0 File(s) copied"))
    })?;
    let (source, target) = match &line.rest[..] {
        [] => return Err(fatal("Invalid number of parameters\r\n0 File(s) copied")),
        [source] => (source.replace('/', "\\"), ".".to_owned()),
        [source, target] => (source.replace('/', "\\"), target.replace('/', "\\")),
        _ => return Err(fatal("Invalid number of parameters\r\n0 File(s) copied")),
    };
    let mut since = None;
    if line.has("d") {
        since = Some(match line.value("d") {
            Some(day) => Some(
                forfiles::parse_date(day)
                    .ok_or_else(|| fatal("Invalid date\r\n0 File(s) copied"))?,
            ),
            None => None,
        });
    }
    let mut exclude = Vec::new();
    for list in line.values("exclude").flat_map(|list| list.split('+')) {
        let text = fs::read(list)
            .map_err(|_| fatal(format!("Can't read file: {list}\r\n\r\n0 File(s) copied")))?;
        let text = String::from_utf8_lossy(&text).to_lowercase();
        exclude.extend(
            text.lines()
                .map(str::trim)
                .filter(|one| !one.is_empty())
                .map(str::to_owned),
        );
    }
    let (folder, pattern) = match Path::new(&source).is_dir() {
        true => (source.as_str(), "*"),
        false => split(&source),
    };
    let is_many = has_wildcards(pattern) || Path::new(&source).is_dir();
    // In a batch file it is as with `/y`, unless `COPYCMD` or the switches say otherwise.
    let last = line
        .switches
        .iter()
        .rfind(|(name, _)| name == "y" || name == "-y");
    let replace_all = match last {
        Some((name, _)) => name == "y",
        None => words::variable("COPYCMD").to_lowercase().contains("/y"),
    };
    let mut copy = Copy {
        since,
        exclude,
        replace_all,
        pattern: pattern.to_owned(),
        count: 0,
        output: Output::new(),
        line,
    };
    let folder = if folder.is_empty() { "." } else { folder };
    let below = copy.line.has("s") || copy.line.has("e");
    let one = Path::new(folder).join(pattern);
    if !is_many && !one.exists() && !below {
        return Err(fatal(format!(
            "File not found - {pattern}\r\n0 File(s) copied"
        )));
    }
    if !Path::new(folder).is_dir() {
        return Err(fatal(format!(
            "File not found - {pattern}\r\n0 File(s) copied"
        )));
    }
    let to_folder = is_folder(&target, &copy.line, is_many);
    let whole = |path: &str| full(path).to_lowercase() + "\\";
    let done = if to_folder {
        if below && whole(&target).starts_with(&whole(folder)) {
            Err(fatal("Cannot perform a cyclic copy"))
        } else {
            let relative = match folder {
                "." => PathBuf::new(),
                folder => PathBuf::from(folder),
            };
            let start = if relative.as_os_str().is_empty() {
                "".as_ref()
            } else {
                relative.as_path()
            };
            copy.folder(start, Path::new(&target))
        }
    } else if is_many {
        // Every file to the same one: the last one stays.
        copy.replace_all = true;
        words::expand(&one.to_string_lossy())
            .iter()
            .try_for_each(|file| copy.file(file, Path::new(&target)))
    } else {
        copy.file(Path::new(&source), Path::new(&target))
    };
    if let Err(failure) = &done {
        copy.output.line(&failure.text);
    }
    copy.output.line(&match copy.line.has("l") {
        true => format!("{} File(s)", copy.count),
        false => format!("{} File(s) copied", copy.count),
    });
    Ok(match done {
        Ok(()) => 0,
        Err(_) => 4,
    })
}
