//! The `.inf` files, which say how a driver is installed: the parts of the file, as Microsoft
//! documents them. It only reads them: installing is up to `setupapi`
//! (`usuario/kernel32/src/devices/install.rs`).

#![no_std]

extern crate alloc;

pub mod catalogue;
mod read;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Line {
    /// What goes before the equals sign, or nothing.
    pub key: String,
    pub fields: Vec<String>,
}

impl Line {
    /// Empty if it is not there.
    pub fn field(&self, at: usize) -> &str {
        self.fields.get(at).map_or("", String::as_str)
    }

    pub fn number(&self, at: usize) -> Option<u32> {
        number(self.field(at))
    }
}

#[derive(Clone, Default, Debug)]
struct Section {
    name: String,
    lines: Vec<Line>,
}

/// For which Windows it has to be.
#[derive(Clone, Copy)]
pub struct System {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

#[derive(Clone, Default, Debug)]
pub struct Inf {
    sections: Vec<Section>,
}

/// A device that the file knows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Model {
    pub maker: String,
    pub description: String,
    /// The section that installs it, without what goes after its name.
    pub section: String,
    /// The first one is the one of the device, and the others are compatible ones.
    pub ids: Vec<String>,
}

/// A file to copy.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Copy {
    /// From the folder of the `.inf`.
    pub source: String,
    pub name: String,
    /// The number of the folder, and what is inside it.
    pub folder: u32,
    pub inside: String,
}

/// Where a value of the registry goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Root {
    /// The key of what is being installed.
    Own,
    Machine,
    Classes,
    User,
    Users,
}

/// What a line of `AddReg` asks for.
#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    pub root: Root,
    pub key: String,
    pub name: String,
    pub action: Action,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    /// Only the key.
    Create,
    Delete,
    Set {
        /// `REG_…`
        kind: u32,
        data: Vec<u8>,
        when: When,
    },
    /// Adds texts to a list.
    Append(Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    Always,
    IfAbsent,
    IfPresent,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Service {
    pub name: String,
    /// It is the one of the device.
    pub is_own: bool,
    pub shown: String,
    pub description: String,
    pub kind: u32,
    pub start: u32,
    pub on_error: u32,
    pub binary: String,
    pub group: String,
    /// The section, for its `AddReg`.
    pub section: String,
}

/// As they are written: with `0x`, or in decimal.
pub fn number(text: &str) -> Option<u32> {
    let text = text.trim();
    let hexadecimal = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    match hexadecimal {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => (text.parse().ok()).or_else(|| Some(text.parse::<i32>().ok()? as u32)),
    }
}

/// How good what goes after the name of a section is for this computer: `NTamd64.10.0...16299` and
/// others. `None` if it is for another one.
fn fitness(decoration: &str, system: System) -> Option<(u32, u32, u32, bool)> {
    let start = decoration.get(..2)?;
    if !start.eq_ignore_ascii_case("nt") {
        return None;
    }
    let mut parts = decoration[2..].split('.');
    let is_own = match parts.next()? {
        "" => false,
        machine if machine.eq_ignore_ascii_case("amd64") => true,
        _ => return None,
    };
    let mut next = || parts.next().filter(|part| !part.is_empty()).map(number);
    let mut version = [0; 5];
    for part in &mut version {
        if let Some(value) = next() {
            *part = value?;
        }
    }
    let [major, minor, product, _, build] = version;
    /// Only the servers have another one.
    const WORKSTATION: u32 = 1;
    let wanted = (major, minor, build);
    let is_right = matches!(product, 0 | WORKSTATION);
    (is_right && wanted <= (system.major, system.minor, system.build))
        .then_some((major, minor, build, is_own))
}

impl Inf {
    /// `language`: that of the texts that are wanted, as in `Strings.0C0A`.
    pub fn read(bytes: &[u8], language: u16) -> Self {
        read::read(bytes, language)
    }

    /// Changes each `%12%` for the folder that has that number. Those that are not known stay.
    pub fn put_folders(&mut self, folder: impl Fn(u32) -> Option<String>) {
        let known = |name: &str| {
            let is_number = !name.is_empty() && name.bytes().all(|one| one.is_ascii_digit());
            let path = folder(number(name).filter(|_| is_number)?)?;
            Some(path.trim_end_matches('\\').into())
        };
        for line in self.sections.iter_mut().flat_map(|one| &mut one.lines) {
            for field in line.fields.iter_mut().filter(|one| one.contains('%')) {
                *field = read::replace(field, known);
            }
        }
    }

    /// The lines of a section. The names are the same in capital letters.
    pub fn section(&self, name: &str) -> Option<&[Line]> {
        let mut all = self.sections.iter();
        let found = all.find(|section| section.name.eq_ignore_ascii_case(name));
        found.map(|section| &section.lines[..])
    }

    pub fn section_names(&self) -> impl Iterator<Item = &str> {
        self.sections.iter().map(|section| section.name.as_str())
    }

    fn lines(&self, name: &str) -> &[Line] {
        self.section(name).unwrap_or_default()
    }

    /// Those of a section with that key.
    pub fn keyed<'a>(&'a self, section: &str, key: &'a str) -> impl Iterator<Item = &'a Line> {
        let lines = self.lines(section).iter();
        lines.filter(move |line| line.key.eq_ignore_ascii_case(key))
    }

    /// The first value of a key.
    pub fn value(&self, section: &str, key: &str) -> &str {
        let lines = self.lines(section).iter();
        let mut lines = lines.filter(|line| line.key.eq_ignore_ascii_case(key));
        lines.next().map_or("", |line| line.field(0))
    }

    /// Whether it is one of drivers of this kind of Windows.
    pub fn is_of_nt(&self) -> bool {
        let signature = self.value("Version", "Signature");
        ["$windows nt$", "$chicago$"]
            .iter()
            .any(|one| signature.eq_ignore_ascii_case(one))
    }

    pub fn class(&self) -> &str {
        self.value("Version", "Class")
    }

    /// Between braces.
    pub fn class_id(&self) -> &str {
        self.value("Version", "ClassGuid")
    }

    pub fn provider(&self) -> &str {
        self.value("Version", "Provider")
    }

    /// The date, `mm/dd/yyyy`, and the version.
    pub fn version(&self) -> (&str, &str) {
        let line = self.keyed("Version", "DriverVer").next();
        line.map_or(("", ""), |line| (line.field(0), line.field(1)))
    }

    /// Of a section that may be there several times, for different computers, the best one.
    pub fn decorated(&self, name: &str, system: System) -> Option<&str> {
        let of_this = |section: &'_ Section| {
            let start = section.name.get(..name.len())?;
            if !start.eq_ignore_ascii_case(name) {
                return None;
            }
            match section.name[name.len()..].strip_prefix('.') {
                Some(decoration) => Some((true, fitness(decoration, system)?)),
                None => (section.name.len() == name.len()).then_some((false, (0, 0, 0, false))),
            }
        };
        let all = self.sections.iter();
        let fitting = all.filter_map(|section| Some((of_this(section)?, section)));
        let best = fitting.max_by_key(|&(fitness, _)| fitness);
        best.map(|(_, section)| section.name.as_str())
    }

    /// Those of this kind of computer: the ones of others are not for it.
    pub fn models(&self, system: System) -> Vec<Model> {
        let mut all = Vec::new();
        for maker in self.lines("Manufacturer") {
            // Without a section, it is the name itself.
            let section = match maker.field(0) {
                "" => &maker.key,
                section => section,
            };
            let others = maker.fields.iter().skip(1);
            let fitting = others.filter_map(|one| Some((fitness(one, system)?, one)));
            let best = fitting
                .filter(|(fitness, _)| fitness.3)
                .max_by_key(|one| one.0);
            let Some((_, decoration)) = best else {
                continue;
            };
            for line in self.lines(&format!("{section}.{decoration}")) {
                let ids = line.fields.iter().skip(1).filter(|id| !id.is_empty());
                all.push(Model {
                    maker: match maker.key.is_empty() {
                        true => section.into(),
                        false => maker.key.clone(),
                    },
                    description: line.key.clone(),
                    section: line.field(0).into(),
                    ids: ids.cloned().collect(),
                });
            }
        }
        all
    }

    /// The best one for a device, and how good it is, as Windows counts it: the lower the better.
    pub fn best(
        &self,
        hardware: &[String],
        compatible: &[String],
        system: System,
    ) -> Option<(u32, Model, String)> {
        let fitting = self.fitting(hardware, compatible, system);
        fitting.into_iter().min_by_key(|one| one.0)
    }

    /// All those that are good for a device, with how good they are and the ID that they have in common.
    pub fn fitting(
        &self,
        hardware: &[String],
        compatible: &[String],
        system: System,
    ) -> Vec<(u32, Model, String)> {
        let rank = |model: &Model| {
            let of = |list: &[String], start: u32| {
                let found = list.iter().enumerate().flat_map(|(at, id)| {
                    let same = model.ids.iter().enumerate();
                    let same = same.filter(move |(_, own)| own.eq_ignore_ascii_case(id));
                    same.map(move |(own, _)| {
                        let others = if own == 0 {
                            0
                        } else {
                            0x1000 + own as u32 * 0x100
                        };
                        (start + others + at as u32, id.clone())
                    })
                });
                found.min_by_key(|one: &(u32, String)| one.0)
            };
            of(hardware, 0).or_else(|| of(compatible, 0x2000))
        };
        let models = self.models(system).into_iter();
        let fitting = models.filter_map(|model| {
            let (rank, id) = rank(&model)?;
            Some((rank, model, id))
        });
        fitting.collect()
    }

    /// What the `CopyFiles` of a section ask for.
    pub fn copies(&self, section: &str) -> Vec<Copy> {
        let mut all = Vec::new();
        for list in self
            .keyed(section, "CopyFiles")
            .flat_map(|line| &line.fields)
        {
            if let Some(name) = list.strip_prefix('@') {
                all.push(self.copy(name, name, None));
                continue;
            }
            for line in self.lines(list) {
                let name = line.field(0);
                let source = match line.field(1) {
                    "" => name,
                    source => source,
                };
                if !name.is_empty() {
                    all.push(self.copy(name, source, Some(list)));
                }
            }
        }
        all
    }

    fn copy(&self, name: &str, source: &str, list: Option<&String>) -> Copy {
        let own = list.and_then(|list| self.keyed("DestinationDirs", list).next());
        let usual = self.keyed("DestinationDirs", "DefaultDestDir").next();
        let folder = own.or(usual);
        /// The folder of the system.
        const USUAL: u32 = 11;
        Copy {
            source: self.source(source),
            name: name.into(),
            folder: folder.and_then(|line| line.number(0)).unwrap_or(USUAL),
            inside: folder.map_or("", |line| line.field(1)).into(),
        }
    }

    /// Where a file is, from the folder of the `.inf`.
    pub fn source(&self, name: &str) -> String {
        let find = |section: &str, key: &str| {
            let own = format!("{section}.amd64");
            let found = self.keyed(&own, key).next().cloned();
            found.or_else(|| self.keyed(section, key).next().cloned())
        };
        let mut path = String::new();
        let mut enter = |folder: &str| {
            let folder = folder.trim_matches('\\');
            if !folder.is_empty() {
                path.push_str(folder);
                path.push('\\');
            }
        };
        if let Some(file) = find("SourceDisksFiles", name) {
            if let Some(disk) = find("SourceDisksNames", file.field(0)) {
                enter(disk.field(3));
            }
            enter(file.field(1));
        }
        path + name
    }

    /// Every file that goes with it, for keeping them together: those that it says that it has, and
    /// its catalogue.
    pub fn files(&self) -> Vec<String> {
        let mut all = Vec::new();
        let mut add = |path: String| {
            let is_known = |one: &String| one.eq_ignore_ascii_case(&path);
            if !all.iter().any(is_known) {
                all.push(path);
            }
        };
        for section in ["SourceDisksFiles", "SourceDisksFiles.amd64"] {
            let named = self
                .lines(section)
                .iter()
                .filter(|line| !line.key.is_empty());
            named.for_each(|line| add(self.source(&line.key)));
        }
        for key in ["CatalogFile", "CatalogFile.NT", "CatalogFile.NTamd64"] {
            let name = self.value("Version", key);
            if !name.is_empty() {
                add(name.into());
            }
        }
        all
    }

    /// What the `AddReg` and `DelReg` of a section ask for, in that order.
    pub fn changes(&self, section: &str) -> Vec<Change> {
        let lists = |key: &'static str| {
            let names = self.keyed(section, key).flat_map(|line| &line.fields);
            names.flat_map(|name| self.lines(name))
        };
        let mut all: Vec<Change> = lists("DelReg").filter_map(removal).collect();
        all.extend(lists("AddReg").filter_map(change));
        all
    }

    /// Those that a section, which already ends in `.Services`, installs. Of those that are in the files
    /// of Windows, only WinUSB is known, and it has nothing but its name.
    pub fn services(&self, section: &str) -> Vec<Service> {
        const OF_DEVICE: u32 = 2;
        const ON_DEMAND: u32 = 3;
        let added = self.keyed(section, "AddService");
        let services = added.filter(|line| !line.field(0).is_empty() && !line.field(2).is_empty());
        let one = |line: &Line| {
            let own = line.field(2);
            let value = |key: &str| String::from(self.value(own, key));
            let number = |key: &str, usual| number(self.value(own, key)).unwrap_or(usual);
            Service {
                name: line.field(0).into(),
                is_own: line.number(1).unwrap_or(0) & OF_DEVICE != 0,
                shown: value("DisplayName"),
                description: value("Description"),
                kind: number("ServiceType", 1),
                start: number("StartType", ON_DEMAND),
                on_error: number("ErrorControl", 1),
                binary: value("ServiceBinary"),
                group: value("LoadOrderGroup"),
                section: own.into(),
            }
        };
        let mut all: Vec<Service> = services.map(one).collect();
        if self.needs(section, "WINUSB.NT.Services") && !all.iter().any(|one| one.is_own) {
            all.push(Service {
                name: "WinUSB".into(),
                is_own: true,
                ..Service::default()
            });
        }
        all
    }

    /// Whether a section asks for that one of an `.inf` of Windows.
    fn needs(&self, section: &str, other: &str) -> bool {
        let names = self.keyed(section, "Needs").flat_map(|line| &line.fields);
        names
            .into_iter()
            .any(|name| name.eq_ignore_ascii_case(other))
    }
}

fn place(line: &Line) -> Option<(Root, String, String)> {
    const ROOTS: [(&str, Root); 5] = [
        ("HKR", Root::Own),
        ("HKLM", Root::Machine),
        ("HKCR", Root::Classes),
        ("HKCU", Root::User),
        ("HKU", Root::Users),
    ];
    let mut roots = ROOTS.into_iter();
    let (_, root) = roots.find(|one| one.0.eq_ignore_ascii_case(line.field(0)))?;
    let key = line.field(1).trim_matches('\\');
    Some((root, key.into(), line.field(2).into()))
}

/// Without the name of a value, the whole key goes: that is for whoever does it.
fn removal(line: &Line) -> Option<Change> {
    let (root, key, name) = place(line)?;
    Some(Change {
        root,
        key,
        name,
        action: Action::Delete,
    })
}

fn wide(texts: &[&str], is_list: bool) -> Vec<u8> {
    let mut units: Vec<u16> = Vec::new();
    for text in texts {
        units.extend(text.encode_utf16().chain([0]));
    }
    if is_list {
        units.push(0);
    }
    units.into_iter().flat_map(u16::to_le_bytes).collect()
}

fn change(line: &Line) -> Option<Change> {
    /// `FLG_ADDREG_…`.
    const BINARY: u32 = 0x1;
    const IF_ABSENT: u32 = 0x2;
    const DELETE: u32 = 0x4;
    const APPEND: u32 = 0x8;
    const ONLY_KEY: u32 = 0x10;
    const IF_PRESENT: u32 = 0x20;
    const TEXTS: u32 = 0x1_0000;
    const EXPANDABLE: u32 = 0x2_0000;
    const NUMBER: u32 = 0x1_0001;
    const NONE: u32 = 0x2_0001;
    const LONG_NUMBER: u32 = 0xB_0001;
    const KIND: u32 = 0xFFFF_0001;
    let (root, key, name) = place(line)?;
    let flags = match line.field(3) {
        "" => 0,
        text => number(text)?,
    };
    let values: Vec<&str> = line.fields.iter().skip(4).map(String::as_str).collect();
    // Numbers can also be written byte by byte.
    let bytes = |size: usize| {
        let bytes: Option<Vec<u8>> = values
            .iter()
            .filter(|one| !one.is_empty())
            .map(|one| u8::from_str_radix(one.trim_start_matches("0x"), 16).ok())
            .collect();
        bytes.filter(|bytes| size == 0 || bytes.len() == size)
    };
    let first = values.first().copied().unwrap_or_default();
    let (kind, data) = match flags & KIND {
        0 => (1, wide(&[first], false)),
        EXPANDABLE => (2, wide(&[first], false)),
        BINARY => (3, bytes(0)?),
        NUMBER if values.len() == 4 => (4, bytes(4)?),
        NUMBER => (4, number(first).unwrap_or(0).to_le_bytes().into()),
        TEXTS => (7, wide(&values, true)),
        NONE => (0, bytes(0)?),
        LONG_NUMBER => (11, bytes(8)?),
        // Any other type is in the high half.
        other => (other >> 16, bytes(0)?),
    };
    let when = match flags & (IF_ABSENT | IF_PRESENT) {
        0 => When::Always,
        IF_PRESENT => When::IfPresent,
        _ => When::IfAbsent,
    };
    let action = match flags {
        _ if flags & DELETE != 0 => Action::Delete,
        _ if flags & ONLY_KEY != 0 => Action::Create,
        _ if flags & APPEND != 0 => Action::Append(values.iter().map(|&one| one.into()).collect()),
        // Without a name nor a value, only the key.
        _ if name.is_empty() && line.fields.len() <= 3 => Action::Create,
        _ => Action::Set { kind, data, when },
    };
    Some(Change {
        root,
        key,
        name,
        action,
    })
}
