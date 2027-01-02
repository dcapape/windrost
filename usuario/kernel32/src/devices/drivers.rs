//! The store of drivers: those that have been added, installed or not. As in Windows, each one has
//! its folder in `DriverStore`, and its `.inf`, a copy in `C:\Windows\INF`, whose name (`oem1.inf`)
//! is the one by which it is known.
//!
//! Those that come with windrost are in a folder of their own, and keep their name: updating the system
//! changes them, and nobody takes them out. They are not loaded until there is a device for them.

use super::nodes::Node;
use super::saved::{self, Key, MACHINE, Result};
use super::signature::{self, Asking};
use crate::error;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::date::Date;
use comun::nt::WINDOWS_VERSION;
use inf::{Inf, Model, System};
use sha2::{Digest, Sha256};

pub const FILES: &str = r"C:\Windows\INF";
const STORE: &str = r"C:\Windows\System32\DriverStore\FileRepository";
const BUILT_IN: &str = r"C:\Windows\System32\DriverStore\InBox";
const DATABASE: &str = r"SYSTEM\DriverDatabase\DriverInfFiles";

const WRONG_STYLE: u32 = 0xE000_0100;
const NOT_OF_NT: u32 = 0xE000_022D;

pub const SYSTEM: System = {
    let [major, minor, build] = WINDOWS_VERSION;
    System {
        major,
        minor,
        build,
    }
};

#[derive(Clone)]
pub struct Package {
    /// `oem1.inf`.
    pub name: String,
    /// The folder where all its files are.
    pub folder: String,
    /// The `.inf`, in that folder.
    pub path: String,
    pub inf: Inf,
}

impl Package {
    /// The name that it had.
    pub fn original(&self) -> &str {
        let folder = self.folder.rsplit('\\').next().unwrap_or_default();
        folder
            .rsplit_once("_amd64_")
            .map_or(folder, |(name, _)| name)
    }

    /// It comes with windrost.
    pub fn is_built_in(&self) -> bool {
        self.folder.starts_with(BUILT_IN)
    }

    /// The version and the date, as numbers.
    pub fn age(&self) -> (i64, [u32; 4]) {
        let (date, version) = self.inf.version();
        let mut numbers = [0; 4];
        for (number, text) in numbers.iter_mut().zip(version.split('.')) {
            *number = text.trim().parse().unwrap_or(0);
        }
        (read_date(date), numbers)
    }
}

/// `mm/dd/yyyy`, as `FILETIME`.
pub fn read_date(text: &str) -> i64 {
    let mut parts = text
        .split(['/', '-'])
        .map(|part| part.trim().parse::<i64>());
    let mut next = || parts.next()?.ok();
    let (Some(month), Some(day), Some(year)) = (next(), next(), next()) else {
        return 0;
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1601..=9999).contains(&year) {
        return 0;
    }
    let date = Date {
        year,
        month,
        day,
        hour: 0,
        minute: 0,
        second: 0,
    };
    date.to_units()
}

/// The language of the texts of the `.inf` files: that of whoever installs them.
pub fn read_inf(data: &[u8], folder: &str) -> Inf {
    let mut inf = Inf::read(data, crate::ui_languages::GetUserDefaultUILanguage());
    inf.put_folders(|number| folder_of(number, folder));
    inf
}

/// What the numbers of the folders are. `own`: that of the `.inf`.
fn folder_of(number: u32, own: &str) -> Option<String> {
    let folder = match number {
        1 | 13 => own,
        10 => r"C:\Windows",
        11 => r"C:\Windows\System32",
        12 => r"C:\Windows\System32\drivers",
        17 => FILES,
        18 => r"C:\Windows\Help",
        20 => r"C:\Windows\Fonts",
        24 | 30 => "C:",
        50 => r"C:\Windows\System",
        16422 => r"C:\Program Files",
        16426 => r"C:\Program Files (x86)",
        16427 => r"C:\Program Files\Common Files",
        16428 => r"C:\Program Files (x86)\Common Files",
        16419 => r"C:\ProgramData",
        _ => return None,
    };
    Some(folder.into())
}

pub fn place_of(copy: &inf::Copy, own: &str) -> Result<String> {
    let folder = folder_of(copy.folder, own).ok_or(error::NOT_SUPPORTED)?;
    let inside = copy.inside.trim_matches('\\');
    Ok(match inside.is_empty() {
        true => format!(r"{folder}\{}", copy.name),
        false => format!(r"{folder}\{inside}\{}", copy.name),
    })
}

fn open(name: &str) -> Option<Package> {
    let key = Key::open(MACHINE, &format!(r"{DATABASE}\{name}")).ok()?;
    let own = key.text("Active");
    let folder = format!(r"{STORE}\{own}");
    let (original, _) = own.rsplit_once("_amd64_")?;
    let path = format!(r"{folder}\{original}");
    let inf = read_inf(&saved::read(&path).ok()?, &folder);
    Some(Package {
        name: name.into(),
        folder,
        path,
        inf,
    })
}

/// One of those that come with windrost, by its name.
fn open_built_in(name: &str) -> Option<Package> {
    let name = name.to_ascii_lowercase();
    let own = name.strip_suffix(".inf")?;
    let folder = format!(r"{BUILT_IN}\{own}");
    let path = format!(r"{folder}\{name}");
    let inf = read_inf(&saved::read(&path).ok()?, &folder);
    Some(Package {
        name,
        folder,
        path,
        inf,
    })
}

/// All of them, in order: first those that come with windrost.
pub fn all() -> Vec<Package> {
    let built_in = saved::folders(BUILT_IN);
    let built_in = built_in
        .iter()
        .filter_map(|own| open_built_in(&format!("{own}.inf")));
    let names = Key::open(MACHINE, DATABASE).map(|key| key.children());
    let mut added: Vec<_> = names.unwrap_or_default();
    added.sort_by_key(|name| number_of(name));
    built_in
        .chain(added.iter().filter_map(|name| open(name)))
        .collect()
}

fn number_of(name: &str) -> Option<u32> {
    let own = name.get(..3)?.eq_ignore_ascii_case("oem");
    let rest = name.get(3..)?.split('.').next()?;
    rest.parse().ok().filter(|_| own)
}

pub fn find(name: &str) -> Option<Package> {
    // Its path will also do.
    let name = name.rsplit('\\').next()?;
    match number_of(name) {
        Some(number) => open(&format!("oem{number}.inf")),
        None => open_built_in(name),
    }
}

/// One that is not in the store.
pub fn outside(path: &str) -> Result<Package> {
    let (from, _) = path.rsplit_once('\\').ok_or(error::INVALID_PARAMETER)?;
    let inf = read_inf(&saved::read(path)?, from);
    if inf.section("Version").is_none() || inf.section_names().count() < 2 {
        return Err(WRONG_STYLE);
    }
    if !inf.is_of_nt() || inf.class_id().is_empty() {
        return Err(NOT_OF_NT);
    }
    Ok(Package {
        name: String::new(),
        folder: from.into(),
        path: path.into(),
        inf,
    })
}

/// Adds a driver, with its files. If it was already there, it is the same one, and nothing is asked.
pub fn add(path: &str, asking: Asking) -> Result<Package> {
    let (from, original) = path.rsplit_once('\\').ok_or(error::INVALID_PARAMETER)?;
    let data = saved::read(path)?;
    let inf = outside(path)?.inf;
    let files = inf.files();
    // Two versions can have the same `.inf`.
    let mut sum = Sha256::new();
    sum.update(&data);
    let mut contents = Vec::new();
    for file in &files {
        match saved::read(&format!(r"{from}\{file}")) {
            Ok(data) => {
                sum.update(&data);
                contents.push((file, data));
            }
            // Then it is not signed.
            Err(_) if file.to_ascii_lowercase().ends_with(".cat") => {}
            Err(error) => return Err(error),
        }
    }
    let sum: String = sum.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let own = format!("{}_amd64_{sum}", original.to_ascii_lowercase());
    let folder = format!(r"{STORE}\{own}");
    let known = all();
    if let Some(same) = known.into_iter().find(|one| one.folder == folder) {
        return Ok(same);
    }
    let place = |file: &str| format!(r"{folder}\{file}");
    for (file, data) in contents {
        let place = place(file);
        saved::make_place(&place)?;
        saved::write(&place, &data)?;
    }
    let place = place(&original.to_ascii_lowercase());
    saved::make_place(&place)?;
    saved::write(&place, &data)?;
    // What is checked is what is going to be used, and not where it comes from, which could change.
    let allowed = signature::allow(
        &Package {
            name: String::new(),
            folder: folder.clone(),
            path: place,
            inf,
        },
        asking,
    );
    if let Err(error) = allowed {
        _ = saved::delete_folder(&folder);
        return Err(error);
    }
    let name = (0..)
        .map(|number| format!("oem{number}.inf"))
        .find(|name| !saved::exists(&format!(r"{FILES}\{name}")))
        .unwrap_or_default();
    let copy = format!(r"{FILES}\{name}");
    saved::make_place(&copy)?;
    saved::write(&copy, &data)?;
    let key = Key::create(MACHINE, &format!(r"{DATABASE}\{name}"))?;
    key.set_text("Active", &own)?;
    open(&name).ok_or(error::INVALID_DATA)
}

/// It must not be in use.
pub fn remove(package: &Package) -> Result {
    if package.is_built_in() {
        return Err(error::ACCESS_DENIED);
    }
    saved::delete_key(MACHINE, &format!(r"{DATABASE}\{}", package.name))?;
    saved::delete_file(&format!(r"{FILES}\{}", package.name))?;
    saved::delete_folder(&package.folder)
}

/// A driver that is good for a device.
pub struct Choice {
    pub package: Package,
    pub model: Model,
    /// The ID that they have in common.
    pub matching: String,
    /// The lower the better.
    pub rank: u32,
}

impl Choice {
    fn new(package: Package, node: &Node) -> Option<Self> {
        let (hardware, compatible) = (&node.hardware, &node.compatible);
        let (rank, model, matching) = package.inf.best(hardware, compatible, SYSTEM)?;
        Some(Self {
            package,
            model,
            matching,
            rank,
        })
    }

    /// The best ones are the highest: closer to the device, then newer.
    pub fn order(&self) -> impl Ord + use<> {
        (core::cmp::Reverse(self.rank), self.package.age())
    }

    pub fn is_better(&self, other: &Self) -> bool {
        self.order() > other.order()
    }
}

/// All the ways in which a driver is good for a device.
pub fn choices(package: Package, node: &Node) -> Vec<Choice> {
    let (hardware, compatible) = (&node.hardware, &node.compatible);
    let fitting = package.inf.fitting(hardware, compatible, SYSTEM);
    let choice = |(rank, model, matching)| Choice {
        package: package.clone(),
        model,
        matching,
        rank,
    };
    fitting.into_iter().map(choice).collect()
}

/// That one of them, by its section and its description.
pub fn choose_model(
    package: Package,
    node: &Node,
    section: &str,
    description: &str,
) -> Option<Choice> {
    let mut all = choices(package, node).into_iter();
    all.find(|one| one.model.section == section && one.model.description == description)
}

/// By the name of its folder, which no other one has, not even later: `oem1.inf` can be another one.
pub fn in_folder(own: &str) -> Option<Package> {
    let is_it = |one: &Package| one.folder.rsplit('\\').next() == Some(own);
    all().into_iter().find(is_it)
}

/// `None` if it is not for that device.
pub fn choose(package: Package, node: &Node) -> Option<Choice> {
    Choice::new(package, node)
}

pub fn best(node: &Node) -> Option<Choice> {
    best_of(&all(), node)
}

/// The same, for whoever asks for several devices: reading all of them takes a while.
pub fn best_of(all: &[Package], node: &Node) -> Option<Choice> {
    let is_for = |one: &&Package| {
        let (hardware, compatible) = (&node.hardware, &node.compatible);
        one.inf.best(hardware, compatible, SYSTEM).is_some()
    };
    let fitting = all.iter().filter(is_for);
    let fitting = fitting.filter_map(|one| Choice::new(one.clone(), node));
    fitting.reduce(|best, one| if one.is_better(&best) { one } else { best })
}

/// The section that installs it, and the one of its services.
pub fn sections(choice: &Choice) -> (String, String) {
    let own = &choice.model.section;
    let section = choice.package.inf.decorated(own, SYSTEM);
    let section = section.unwrap_or(own).to_string();
    let services = format!("{section}.Services");
    (section, services)
}
