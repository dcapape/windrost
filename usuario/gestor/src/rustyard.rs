//! The apps in the list of Rustyard (<https://github.com/rustyardorg/rustyard>), which are added to
//! those of the catalog. It is the same file Rustyard reads: it has the latest version of each app,
//! already reviewed, with its download and its SHA-256.
//!
//! Only what is needed is kept of it, with a line for each app (see `summary`). Which file goes with
//! Windows and which program is the main one are decided as Rustyard does.

use super::catalog::{self, App};
use super::json::Json;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Those we have a copy of with changes: the original is never offered, whatever its name there. If
/// ours can be installed, with what name.
const OURS: [(&str, Option<&str>); 3] = [
    ("rustyardorg/rustyard", Some("rustyard")),
    ("sanderlingbrowser/sanderling", Some("sanderling")),
    ("alttrest/rustshell", None),
];

/// Changes when the lines do, so that the ones kept from before are not misread.
const HEADER: &str = "rustyard 1";
/// Start of the line of what Rustyard has withdrawn, and of what is in the catalog with another name.
const WITHDRAWN: &str = "!";
const ALIAS: &str = "=";

/// The latest version of an app, according to the list.
#[derive(Clone, Copy)]
pub struct Listed {
    pub version: &'static str,
    pub date: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size: usize,
    pub hash: Option<&'static str>,
    /// Whether its author says what the program is called.
    pub is_named: bool,
    /// Few people use it yet.
    pub is_new: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zip,
    TarGz,
    Program,
    Installer,
    Other,
}

fn words(name: &str) -> impl Iterator<Item = &str> {
    let words = name.split(|c: char| !c.is_ascii_alphanumeric());
    words.filter(|word| !word.is_empty())
}

fn kind_of(name: &str) -> Kind {
    let is_setup = |word| matches!(word, "setup" | "installer" | "install");
    if name.ends_with(".zip") {
        Kind::Zip
    } else if name.ends_with(".tar.gz") {
        Kind::TarGz
    } else if name.ends_with(".msi") || name.ends_with(".exe") && words(name).any(is_setup) {
        Kind::Installer
    } else if name.ends_with(".exe") {
        Kind::Program
    } else {
        Kind::Other
    }
}

/// `*` is any text and `?` any character, without looking at the case.
fn matches(pattern: &str, text: &str) -> bool {
    let lower = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
    let (pattern, text) = (lower(pattern), lower(text));
    let (mut p, mut t, mut star) = (0, 0, None);
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(&c) if c == '?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((at, from)) = star else { return false };
                star = Some((at, from + 1));
                (p, t) = (at + 1, from + 1);
            }
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// The file for 64-bit Windows, if there is one that is not an installer. With `pattern`, only among
/// those that match it.
pub fn choose<'a>(pattern: &str, names: impl Iterator<Item = &'a str>) -> Option<usize> {
    const NOT_FILES: [&str; 14] = [
        "src",
        "source",
        "sources",
        "debug",
        "dbg",
        "debuginfo",
        "symbols",
        "pdb",
        "checksums",
        "sbom",
        "provenance",
        "vendor",
        "sha256sums",
        "sha512sums",
    ];
    let score = |name: &str| {
        let lower = name.to_ascii_lowercase();
        let contains = |parts: &[&str]| parts.iter().any(|part| lower.contains(part));
        let has = |wanted: &[&str]| words(&lower).any(|word| wanted.contains(&word));
        let kind = match kind_of(&lower) {
            Kind::Zip => 31,
            Kind::TarGz => 30,
            Kind::Program => 25,
            Kind::Installer | Kind::Other => return None,
        };
        if !pattern.is_empty() && !matches(pattern, name) {
            return None;
        }
        let is_windows = contains(&["windows"])
            || has(&["win", "win32", "win64", "msvc", "mingw", "mingw64"])
            || kind == 25 && !contains(&["linux", "darwin", "macos"]);
        let is_other_system = !is_windows && contains(&["linux", "darwin", "macos", "apple"]);
        let is_64 = contains(&["x86_64", "x86-64", "amd64"]) || has(&["x64", "win64", "intel"]);
        let is_other_processor = !is_64
            && (contains(&["aarch64", "arm64", "armv", "i686", "i586", "i386", "riscv"])
                || has(&["arm", "x86", "386", "win32", "ia32"]));
        if is_other_system || is_other_processor {
            return None;
        }
        // With a pattern, whoever put it in the list has already checked it.
        if pattern.is_empty() && (!is_windows || !is_64 || has(&NOT_FILES)) {
            return None;
        }
        let library = match () {
            () if contains(&["msvc"]) => 3,
            () if contains(&["gnu", "mingw"]) => 1,
            () => 2,
        };
        Some(kind + library)
    };
    let mut best: Option<(u32, usize, usize)> = None;
    for (index, name) in names.enumerate() {
        let Some(score) = score(name) else { continue };
        let is_better = best
            .is_none_or(|(most, length, _)| score > most || score == most && name.len() < length);
        if is_better {
            best = Some((score, name.len(), index));
        }
    }
    best.map(|(.., index)| index)
}

/// How much a program looks like the one wanted: 0 is the same. Its name may have the version and the
/// system after it.
fn likeness(path: &str, wanted: &str) -> Option<u32> {
    const SYSTEM: [&str; 13] = [
        "x86", "x64", "64", "amd64", "unknown", "pc", "windows", "win", "win32", "win64", "msvc",
        "gnu", "static",
    ];
    let name = path.rsplit('\\').next()?.to_ascii_lowercase();
    let rest = name.strip_suffix(".exe")?;
    let rest = rest.strip_prefix(&wanted.to_ascii_lowercase()[..])?;
    if rest.is_empty() {
        return Some(0);
    }
    let is_version = |word: &str| {
        let digits = word.trim_start_matches('v');
        digits.bytes().all(|c| c.is_ascii_digit())
    };
    let separators = ['-', '_', '.', '+'];
    let is_extra = |word| SYSTEM.contains(&word) || is_version(word);
    (rest.starts_with(separators) && rest.split(separators).all(is_extra)).then_some(1)
}

/// Which of the files of a download is the program. If its author does not say its name, the one that
/// looks most like the app or, failing that, the one closest to the root.
pub fn main_program<'a>(
    wanted: &str,
    is_named: bool,
    paths: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    const MAX_DEPTH: usize = 4;
    let wanted = wanted.trim_end_matches(".exe");
    let programs = paths.filter_map(|path| {
        let lower = path.to_ascii_lowercase();
        let depth = path.split('\\').count();
        if !lower.ends_with(".exe") || lower.contains("uninstall") || depth > MAX_DEPTH {
            return None;
        }
        let likeness = likeness(path, wanted).or((!is_named).then_some(2))?;
        Some((likeness, depth, path))
    });
    programs.min().map(|(.., path)| path)
}

/// A name with which nothing can leave the folder of the apps, nor take that of the commands.
pub fn is_valid_id(id: &str) -> bool {
    let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_');
    !id.is_empty() && id.len() <= 64 && id.bytes().all(valid) && id != "bin"
}

fn is_valid_program(name: &str) -> bool {
    let valid = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'+');
    !name.is_empty() && !name.starts_with('.') && name.bytes().all(valid)
}

fn group(category: &str) -> &'static str {
    match category {
        "development" => "Development",
        "productivity" => "Productivity",
        "terminal" => "Terminal",
        "system" => "System",
        "server" => "Servers",
        "data" => "Data",
        "games" => "Games",
        "social" => "Social",
        "media" => "Media",
        _ => "Other",
    }
}

/// What is kept of the list, given as Rustyard publishes it. `None` if it is not understood.
pub fn summary(list: &str) -> Option<String> {
    let list = Json::parse(list)?;
    if list.get("schema").and_then(Json::number) != Some(1.0) {
        return None;
    }
    let date = list.get("generated_at").and_then(Json::text)?;
    let mut lines = Vec::new();
    // A section with a warning is experimental.
    let sections = list.get("sections").map(Json::list).unwrap_or_default();
    let sections = sections.iter().filter(|part| part.get("warning").is_none());
    for part in [&list].into_iter().chain(sections) {
        let apps = part.get("apps").map(Json::list).unwrap_or_default();
        lines.extend(apps.iter().filter_map(line));
    }
    // By group, and by name within each one.
    lines.sort_unstable();
    let blocked = list.get("blocked").map(Json::list).unwrap_or_default();
    lines.extend(blocked.iter().filter_map(|block| {
        let versions = block.get("versions").map(Json::list).unwrap_or_default();
        let versions: Vec<_> = versions.iter().filter_map(Json::text).collect();
        let hashes = block.get("sha256").map(Json::list).unwrap_or_default();
        // If only one file is withdrawn, the version may have others that are fine.
        if versions.is_empty() && !hashes.is_empty() {
            return None;
        }
        let id = block.get("app")?.text()?;
        let reason = block.get("reason")?.text()?;
        Some(join(&[WITHDRAWN, id, &versions.join(" "), reason]))
    }));
    Some(alloc::format!("{HEADER}\t{date}\n{}\n", lines.join("\n")))
}

/// The fields of a line, without what would break it.
fn join(fields: &[&str]) -> String {
    let clean = |field: &&str| -> String {
        let field = field.trim().chars();
        field
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };
    fields.iter().map(clean).collect::<Vec<_>>().join("\t")
}

fn line(app: &Json) -> Option<String> {
    let (manifest, meta) = (app.get("manifest")?, app.get("meta")?);
    let text = |json: &'_ Json, name: &str| json.get(name).and_then(Json::text).map(str::to_string);
    let list = |json: &'_ Json, name: &str| -> Vec<String> {
        let items = json.get(name).map(Json::list).unwrap_or_default();
        let items = items.iter().filter_map(Json::text);
        items.map(str::to_string).collect()
    };
    let id = text(manifest, "id").filter(|id| is_valid_id(id))?;
    let repository = text(manifest, "repository")?;
    let repository = repository.strip_prefix("https://github.com/")?;
    let is_same = |other: &str| other.eq_ignore_ascii_case(repository);
    if let Some((_, ours)) = OURS.iter().find(|(original, _)| is_same(original)) {
        return ours.map(|ours| join(&[ALIAS, &id, ours]));
    }
    // What is in the catalog is already known to work, and how.
    let known = catalog::apps().find(|app| is_same(app.repository));
    if let Some(known) = known.or_else(|| catalog::find(&id)) {
        return Some(join(&[ALIAS, &id, known.id]));
    }
    let is_program = text(manifest, "kind").is_none_or(|kind| kind == "app");
    if !is_program
        || !list(meta, "platforms")
            .iter()
            .any(|system| system == "windows")
    {
        return None;
    }
    let windows = manifest
        .get("install")
        .and_then(|install| install.get("windows"));
    let field = |name| windows.and_then(|windows| text(windows, name));
    let (kind, pattern) = (field("type"), field("asset_pattern").unwrap_or_default());
    let is_installer = matches!(kind.as_deref(), Some("exe" | "installer" | "msi"));
    let is_release = matches!(
        kind.as_deref(),
        None | Some("github-release" | "zip" | "tar.gz" | "binary")
    );
    let assets = meta.get("assets").map(Json::list).unwrap_or_default();
    let name = |asset| text(asset, "name").unwrap_or_default();
    let names: Vec<String> = assets.iter().map(name).collect();
    let chosen = match is_release {
        true => choose(&pattern, names.iter().map(String::as_str)),
        false => None,
    };
    let chosen = chosen.map(|index| &assets[index]);
    let binaries = list(manifest, "binaries");
    let program = binaries.first().unwrap_or(&id);
    if !is_valid_program(program) {
        return None;
    }
    let program = alloc::format!("{program}.exe");
    let has_installer = names
        .iter()
        .any(|name| kind_of(&name.to_ascii_lowercase()) == Kind::Installer);
    let reason = match chosen {
        Some(_) => "",
        None if is_installer || has_installer => "solo trae instalador",
        None => "no publica un programa portátil para Windows",
    };
    let of_file = |name| {
        chosen
            .and_then(|asset| text(asset, name))
            .unwrap_or_default()
    };
    let size = chosen.and_then(|asset| asset.get("size")?.number());
    let size = size.unwrap_or(0.0) as usize;
    let digest = of_file("digest");
    let purpose = text(manifest, "description").or_else(|| text(meta, "description"));
    let flags = [
        (!binaries.is_empty(), "named"),
        (meta.get("new_project").is_some(), "new"),
    ];
    let flags: Vec<_> = flags
        .iter()
        .filter(|flag| flag.0)
        .map(|flag| flag.1)
        .collect();
    Some(join(&[
        group(&text(manifest, "category").unwrap_or_default()),
        &id,
        repository,
        &program,
        reason,
        &pattern,
        &text(meta, "license").unwrap_or("desconocida".into()),
        &purpose.unwrap_or_default(),
        &text(meta, "latest_version").unwrap_or_default(),
        &text(meta, "released_at").unwrap_or_default(),
        &of_file("name"),
        &of_file("url"),
        &size.to_string(),
        digest.strip_prefix("sha256:").unwrap_or_default(),
        &flags.join(" "),
    ]))
}

/// When Rustyard made the list a summary comes from, if it is one of these.
pub fn date(summary: &str) -> Option<&str> {
    let line = summary.lines().next()?;
    line.strip_prefix(HEADER)?.strip_prefix('\t')
}

fn app(line: &'static str) -> Option<App> {
    let fields: Vec<&'static str> = line.split('\t').collect();
    let [
        group,
        id,
        repository,
        program,
        reason,
        pattern,
        license,
        purpose,
        version,
        date,
        file,
        url,
        size,
        hash,
        flags,
    ] = fields[..]
    else {
        return None;
    };
    let has = |wanted| flags.split(' ').any(|flag| flag == wanted);
    Some(App {
        id,
        group,
        repository,
        program: if reason.is_empty() {
            Ok(program)
        } else {
            Err(reason)
        },
        library: None,
        published: None,
        elsewhere: None,
        asset: pattern,
        license,
        purpose,
        listed: Some(Listed {
            version,
            date,
            file,
            url,
            size: size.parse().ok()?,
            hash: (!hash.is_empty()).then_some(hash),
            is_named: has("named"),
            is_new: has("new"),
        }),
    })
}

pub fn apps(summary: &'static str) -> impl Iterator<Item = App> {
    summary.lines().skip(1).filter_map(app)
}

/// Finds an app by its name or by that of its program, also if it is in the catalog with another name.
pub fn find(summary: &'static str, name: &str) -> Option<App> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    let alias = summary.lines().find_map(|line| {
        let (id, known) = line.strip_prefix(ALIAS)?.trim_start().split_once('\t')?;
        same(id).then_some(known)
    });
    if let Some(known) = alias {
        return catalog::find(known);
    }
    apps(summary).find(|app| same(app.id)).or_else(|| {
        apps(summary).find(|app| {
            let program = app.program.unwrap_or_default();
            same(program) || same(program.trim_end_matches(".exe"))
        })
    })
}

/// Why Rustyard has withdrawn an app, or that version of it.
pub fn withdrawn<'a>(summary: &'a str, id: &str, version: Option<&str>) -> Option<&'a str> {
    summary.lines().find_map(|line| {
        let mut fields = line.strip_prefix(WITHDRAWN)?.trim_start().split('\t');
        let (app, versions, reason) = (fields.next()?, fields.next()?, fields.next()?);
        let is_affected = versions.is_empty()
            || version.is_some_and(|version| versions.split(' ').any(|other| other == version));
        (app == id && is_affected).then_some(reason)
    })
}
