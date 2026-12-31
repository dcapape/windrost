//! The catalog: which apps there are, where they come from and which file each one downloads.

use super::rustyard::{self, Listed};
use alloc::string::String;
use alloc::vec::Vec;

const TEXT: &str = include_str!("../catalog.txt");

#[derive(Clone, Copy)]
pub struct App {
    pub id: &'static str,
    pub group: &'static str,
    /// `owner/project` on GitHub.
    pub repository: &'static str,
    /// Main executable, or why it cannot be installed.
    pub program: Result<&'static str, &'static str>,
    /// If it is a library and not a program, the name the others look for it by. Others that go
    /// with it may follow (see `libraries`).
    pub library: Option<&'static str>,
    /// What the program is called in the download, if not the same as `program`. The `*` stands for
    /// anything.
    pub published: Option<&'static str>,
    /// If its author does not put the files on GitHub, where they are.
    pub elsewhere: Option<Elsewhere>,
    /// Pieces of the name of the file to download; empty if there is no doubt.
    pub asset: &'static str,
    pub license: &'static str,
    pub purpose: &'static str,
    /// If it is not from here but from the list of Rustyard, what the list says of it.
    pub listed: Option<Listed>,
}

/// A program downloaded from its author's website. The address and the SHA-256 come from the
/// manifest that Microsoft reviews and publishes in the winget repository.
#[derive(Clone, Copy)]
pub struct Elsewhere {
    /// Its name in winget.
    pub package: &'static str,
    /// The author's domain: nothing is downloaded from any other.
    pub domain: &'static str,
}

impl App {
    /// Whether a path in the download is that of the program. It may have more folders in front.
    pub fn is_main(&self, path: &str) -> bool {
        let wanted = self.published.or(self.program.ok()).unwrap_or_default();
        // It may have its folder in front, if there are several with the same name.
        let wanted = wanted.replace('/', "\\").to_ascii_lowercase();
        let path = path.to_ascii_lowercase();
        match wanted.split_once('*') {
            Some((start, end)) => {
                let name = path.rsplit('\\').next().unwrap_or_default();
                let rest = name.strip_prefix(start);
                rest.is_some_and(|rest| rest.ends_with(end))
            }
            None => {
                let before = path.strip_suffix(&wanted[..]);
                before.is_some_and(|before| before.is_empty() || before.ends_with('\\'))
            }
        }
    }

    /// Whether it publishes no releases and what is downloaded is a file from its code.
    pub fn is_source(&self) -> bool {
        self.listed.is_none() && self.asset.contains('/')
    }

    /// Whether it is a font, which is converted when installed (see `icons.rs`).
    pub fn is_font(&self) -> bool {
        self.program.is_ok_and(|program| program.ends_with(".ttf"))
    }

    /// The names its DLLs are looked for by: the main one and those next to it.
    pub fn libraries(&self) -> impl Iterator<Item = &'static str> {
        self.library.unwrap_or_default().split_whitespace()
    }
}

pub fn apps() -> impl Iterator<Item = App> {
    let mut group = "";
    TEXT.lines().filter_map(move |line| {
        if let Some(name) = line.strip_prefix('[') {
            group = name.trim_end_matches(']');
        }
        let mut fields = line.split('|').map(str::trim);
        let mut next = || fields.next();
        let id = next().filter(|id| !id.starts_with(['#', '[']))?;
        let (repository, program, asset) = (next()?, next()?, next()?);
        let (program, library, published) = match program.split_once(" = ") {
            Some((file, name)) if name.ends_with(".exe") => (name, None, Some(file)),
            Some((file, name)) => (file, Some(name), None),
            None => (program, None, None),
        };
        let (elsewhere, asset) = match asset.strip_prefix("winget ") {
            Some(rest) => {
                let (package, rest) = rest.split_once(' ')?;
                let (domain, asset) = rest.split_once(' ')?;
                (Some(Elsewhere { package, domain }), asset)
            }
            None => (None, asset),
        };
        Some(App {
            id,
            group,
            repository,
            program: if program == "-" {
                Err(asset)
            } else {
                Ok(program)
            },
            library,
            published,
            elsewhere,
            asset,
            license: next()?,
            purpose: next()?,
            listed: None,
        })
    })
}

/// Finds an app by its name or by that of its program.
pub fn find(name: &str) -> Option<App> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    apps().find(|app| same(app.id)).or_else(|| {
        apps().find(|app| {
            let program = app.program.unwrap_or_default();
            same(program) || same(program.trim_end_matches(".exe"))
        })
    })
}

/// Of the published files, the one that works for windrost: 64-bit Windows, in a `.zip`, in a `.7z` or
/// as a standalone program, which is not an installer. A `.tar.gz` has to be asked for: it is
/// almost always the one for another system.
pub fn choose<'a>(app: &App, names: impl Iterator<Item = &'a str>) -> Option<usize> {
    const WRONG: [&str; 9] = [
        "aarch64",
        "arm64",
        "i686",
        "i586",
        "setup",
        "installer",
        "darwin",
        "linux",
        "symbols",
    ];
    if app.listed.is_some() {
        return rustyard::choose(app.asset, names);
    }
    if app.is_source() {
        let wanted = app.asset.rsplit('/').next();
        return names
            .enumerate()
            .find_map(|(at, name)| (Some(name) == wanted).then_some(at));
    }
    let hint = app.asset.to_ascii_lowercase();
    let mut candidates: Vec<(u32, usize, usize)> = names
        .enumerate()
        .filter_map(|(index, name)| {
            let name: String = name.to_ascii_lowercase();
            let seven = name.ends_with(".7z");
            let tar = name.ends_with(".tar.gz") && hint.ends_with(".tar.gz");
            let packed = seven || tar || name.ends_with(".zip") || name.ends_with(".exe");
            let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
            let fits = match hint.is_empty() {
                true => has(&["windows", "win64", "-win-"]) && has(&["x86_64", "x64", "win64"]),
                false => hint.split_whitespace().all(|part| name.contains(part)),
            };
            if !packed || !fits || has(&WRONG) {
                return None;
            }
            // The MSVC ones usually have the C library inside, and ask for fewer DLLs. And opening
            // a `.7z` takes much more memory.
            let order = seven as u32 * 2 + !name.contains("msvc") as u32;
            Some((order, name.len(), index))
        })
        .collect();
    candidates.sort_unstable();
    candidates.first().map(|&(.., index)| index)
}
