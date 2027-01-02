//! What is known during the installation: the properties, where each folder and each file goes, and
//! which parts of the program are installed.

use crate::expression::{self, Scope};
use crate::package::{Package, long_name};
use crate::{Result, Stop};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;

pub struct Component {
    pub folder: String,
    pub chosen: bool,
    /// Registry view: the 32-bit one, or the usual one.
    pub view: u32,
    /// The file that represents it, if it is a file.
    pub key_file: String,
    /// Its code, which is the same in all the packages that bring it.
    pub id: String,
    /// What represents it, be it a file, a value of the registry or, if it is empty, its folder.
    pub key_path: String,
    pub attributes: i32,
}

/// What can be asked for a feature or a component, and how they can be (`INSTALLSTATE`).
pub mod place {
    pub const UNKNOWN: i32 = -1;
    pub const ABSENT: i32 = 2;
    pub const LOCAL: i32 = 3;
    pub const SOURCE: i32 = 4;
    pub const DEFAULT: i32 = 5;
}

pub struct Feature {
    pub parent: String,
    pub level: i32,
}

struct Place {
    parent: String,
    /// Its name on disk and in the package. The second is for loose files.
    target: String,
    source: String,
}

#[derive(Default)]
pub struct State {
    pub properties: BTreeMap<String, String>,
    pub components: HashMap<String, Component>,
    /// What has to be installed.
    pub features: HashSet<String>,
    /// The path of each file.
    pub files: HashMap<String, String>,
    /// The folders of the package, ending in `\`.
    pub sources: HashMap<String, String>,
    pub machine: bool,
    /// Only for the user, in the folders of the user.
    pub own: bool,
    /// The features of the package, with the level that their conditions give them.
    pub known: HashMap<String, Feature>,
    /// If the product is already installed, whether it has each feature.
    pub recorded: HashMap<String, bool>,
    /// The components that are already there.
    pub present: HashSet<String>,
    /// What someone has asked for a feature or a component, over what would be chosen.
    pub asked: HashMap<String, i32>,
    pub asked_components: HashMap<String, i32>,
    /// The properties that are folders computed here, and not set by anyone.
    computed: HashSet<String>,
}

impl Scope for State {
    fn property(&self, name: &str) -> Option<String> {
        let value = self.properties.get(name)?;
        (!value.is_empty()).then(|| value.clone())
    }

    fn file(&self, key: &str) -> Option<String> {
        self.files.get(key).cloned()
    }

    fn component(&self, key: &str) -> Option<String> {
        self.components.get(key).map(|found| found.folder.clone())
    }

    fn state(&self, mark: char, name: &str) -> i64 {
        let state = match mark {
            '$' => self.component_state(name).map(|(_, action)| action),
            '&' => self.feature_state(name).map(|(_, action)| action),
            '?' => self.component_state(name).map(|(now, _)| now),
            _ => self.feature_state(name).map(|(now, _)| now),
        };
        // Before knowing what there is, nothing is there.
        let unknown = if "$&".contains(mark) {
            place::UNKNOWN
        } else {
            place::ABSENT
        };
        state.unwrap_or(unknown).into()
    }
}

/// How something is, and how it has to be left.
fn now_and_then(is_there: bool, is_chosen: bool) -> (i32, i32) {
    let then = match (is_there, is_chosen) {
        (_, true) => place::LOCAL,
        (true, false) => place::ABSENT,
        (false, false) => place::UNKNOWN,
    };
    let now = if is_there {
        place::LOCAL
    } else {
        place::ABSENT
    };
    (now, then)
}

fn with_slash(path: &str) -> String {
    format!("{}\\", path.trim_end_matches(['\\', '/']))
}

/// The Windows folders, with the name packages give them.
fn known_folders(machine: bool, redirected: bool) -> Vec<(&'static str, String)> {
    let profile = env::var("USERPROFILE").unwrap_or(r"C:\Users\Public".into());
    let (roaming, local) = (
        format!(r"{profile}\AppData\Roaming"),
        format!(r"{profile}\AppData\Local"),
    );
    let menu = match machine {
        true => r"C:\ProgramData\Microsoft\Windows\Start Menu".into(),
        false => format!(r"{roaming}\Microsoft\Windows\Start Menu"),
    };
    let desktop = if machine {
        r"C:\Users\Public"
    } else {
        &profile
    };
    // For a single user, each thing has its place in their folder.
    let programs = |machine: &str, name: &str| match redirected {
        true => format!(r"{local}\Programs{name}"),
        false => machine.into(),
    };
    vec![
        (
            "AdminToolsFolder",
            format!(r"{menu}\Programs\Administrative Tools"),
        ),
        ("AppDataFolder", roaming.clone()),
        ("CommonAppDataFolder", r"C:\ProgramData".into()),
        (
            "CommonFiles64Folder",
            programs(r"C:\Program Files\Common Files", r"\Common"),
        ),
        (
            "CommonFilesFolder",
            programs(r"C:\Program Files (x86)\Common Files", r"\Common"),
        ),
        ("DesktopFolder", format!(r"{desktop}\Desktop")),
        ("FavoritesFolder", format!(r"{profile}\Favorites")),
        ("FontsFolder", r"C:\Windows\Fonts".into()),
        ("LocalAppDataFolder", local.clone()),
        ("MyPicturesFolder", format!(r"{profile}\Pictures")),
        ("PersonalFolder", format!(r"{profile}\Documents")),
        ("ProgramFiles64Folder", programs(r"C:\Program Files", "")),
        (
            "ProgramFilesFolder",
            programs(r"C:\Program Files (x86)", ""),
        ),
        ("ProgramMenuFolder", format!(r"{menu}\Programs")),
        (
            "SendToFolder",
            format!(r"{roaming}\Microsoft\Windows\SendTo"),
        ),
        ("StartMenuFolder", menu.clone()),
        ("StartupFolder", format!(r"{menu}\Programs\Startup")),
        ("System64Folder", r"C:\Windows\System32".into()),
        ("SystemFolder", r"C:\Windows\SysWOW64".into()),
        ("TempFolder", env::temp_dir().to_string_lossy().into_owned()),
        (
            "TemplateFolder",
            format!(r"{roaming}\Microsoft\Windows\Templates"),
        ),
        ("WindowsFolder", r"C:\Windows".into()),
        ("WindowsVolume", "C:".into()),
    ]
}

impl State {
    /// The properties of the package, those of Windows and, on top, those of whoever installs it.
    pub fn new(package: &mut Package, given: &[(String, String)], level: &str) -> Result<Self> {
        let mut state = Self::default();
        let mut set = |name: &str, value: &str| {
            state.properties.insert(name.into(), value.into());
        };
        // What Windows 10 answers, which stays at 8.1 for packages.
        for (name, value) in [
            ("VersionNT", "603"),
            ("VersionNT64", "603"),
            ("WindowsBuild", "9600"),
            ("ServicePackLevel", "0"),
            ("ServicePackLevelMinor", "0"),
            ("MsiNTProductType", "1"),
            ("VersionMsi", "5.00"),
            ("Msix64", "6"),
            ("MsiAMD64", "6"),
            ("Intel", "6"),
            ("Privileged", "1"),
            ("AdminUser", "1"),
            ("MsiRunningElevated", "1"),
            ("SystemLanguageID", "3082"),
            ("UserLanguageID", "3082"),
            ("ROOTDRIVE", "C:\\"),
            ("INSTALLLEVEL", "1"),
            ("ProductState", "-1"),
            ("ACTION", "INSTALL"),
            ("UILevel", level),
        ] {
            set(name, value);
        }
        set(
            "LogonUser",
            &env::var("USERNAME").unwrap_or("usuario".into()),
        );
        set(
            "ComputerName",
            &env::var("COMPUTERNAME").unwrap_or("WINDROST".into()),
        );
        set("OriginalDatabase", &package.path.to_string_lossy());
        set("DATABASE", &package.path.to_string_lossy());
        let source = package
            .path
            .parent()
            .unwrap_or(&package.path)
            .to_string_lossy();
        set("SourceDir", &with_slash(&source));
        set("SOURCEDIR", &with_slash(&source));
        for row in package.rows("Property")? {
            set(row.text("Property"), row.text("Value"));
        }
        for (name, value) in given {
            set(name, value);
        }

        let is = |state: &Self, name: &str, value: &str| {
            state
                .properties
                .get(name)
                .is_some_and(|found| found == value)
        };
        let redirected = is(&state, "ALLUSERS", "2") && is(&state, "MSIINSTALLPERUSER", "1");
        state.own = redirected;
        state.machine = !redirected && (is(&state, "ALLUSERS", "1") || is(&state, "ALLUSERS", "2"));
        match state.machine {
            true => _ = state.properties.insert("ALLUSERS".into(), "1".into()),
            false => _ = state.properties.remove("ALLUSERS"),
        }
        let folders = known_folders(state.machine, redirected);
        for (name, path) in folders {
            let path = with_slash(&path);
            // The command line can change them too.
            state.properties.entry(name.into()).or_insert(path);
        }
        Ok(state)
    }

    pub fn text(&self, text: &str) -> String {
        expression::text(self, text)
    }

    /// One that is not understood is not met.
    pub fn is(&self, condition: &str) -> bool {
        expression::condition(self, condition).unwrap_or(false)
    }

    pub fn get(&self, name: &str) -> &str {
        self.properties.get(name).map_or("", String::as_str)
    }

    pub fn chosen(&self, component: &str) -> bool {
        self.components
            .get(component)
            .is_some_and(|found| found.chosen)
    }

    /// Asks for a feature. What was asked before for those that contain it, or for those inside it, no
    /// longer counts if both cannot be.
    pub fn ask(&mut self, name: &str, state: i32) {
        let parent = |name: &str| {
            let parent = &self.known.get(name)?.parent;
            (!parent.is_empty() && parent != name).then(|| parent.clone())
        };
        let above = |name: &str| {
            let first = parent(name);
            // A package could have them in a circle.
            let all = std::iter::successors(first, |name| parent(name));
            all.take(self.known.len()).collect::<HashSet<_>>()
        };
        let goes = state == place::ABSENT;
        let parents = above(name);
        let clashes = |other: &String, asked: i32| match goes {
            true => asked != place::ABSENT && above(other).contains(name),
            false => state != place::UNKNOWN && asked == place::ABSENT && parents.contains(other),
        };
        let asked = self.asked.iter();
        let gone: Vec<String> = asked
            .filter(|(other, asked)| clashes(other, **asked))
            .map(|(other, _)| other.clone())
            .collect();
        for other in gone {
            self.asked.remove(&other);
        }
        self.asked.insert(name.into(), state);
    }

    /// How a feature is, and how it will be left.
    pub fn feature_state(&self, name: &str) -> Option<(i32, i32)> {
        self.known.get(name)?;
        let is_there = self.recorded.get(name).is_some_and(|there| *there);
        Some(now_and_then(is_there, self.features.contains(name)))
    }

    pub fn component_state(&self, name: &str) -> Option<(i32, i32)> {
        let component = self.components.get(name)?;
        Some(now_and_then(self.present.contains(name), component.chosen))
    }

    /// The folders that are not where the package says by itself.
    pub fn set_folders(&self) -> Vec<(&str, &str)> {
        let all = self
            .sources
            .keys()
            .filter(|name| !self.computed.contains(*name));
        all.map(|name| (name.as_str(), self.get(name))).collect()
    }

    /// Whether it is already known what is installed and where.
    pub fn is_resolved(&self) -> bool {
        !self.known.is_empty() || !self.components.is_empty()
    }

    /// Decides what is installed and where. It is repeated if someone changes a folder.
    pub fn resolve(&mut self, package: &mut Package) -> Result {
        self.resolve_folders(package)?;
        self.choose_features(package)?;

        self.components.clear();
        let mut wanted = HashSet::new();
        for row in package.rows("FeatureComponents")? {
            if self.features.contains(row.text("Feature_")) {
                wanted.insert(row.text("Component_").to_string());
            }
        }
        let mut components = HashMap::new();
        for row in package.rows("Component")? {
            const REGISTRY_KEY: i32 = 0x4;
            const SOURCE_KEY: i32 = 0x20;
            const BITS_64: i32 = 0x100;
            const VIEW_32: u32 = 0x200;
            let name = row.text("Component").to_string();
            let attributes = row.number("Attributes").unwrap_or(0);
            let is_file = attributes & (REGISTRY_KEY | SOURCE_KEY) == 0;
            let by_features = wanted.contains(&name) && self.is(row.text("Condition"));
            let component = Component {
                folder: self.get(row.text("Directory_")).into(),
                chosen: match self.asked_components.get(&name) {
                    Some(&place::UNKNOWN) => self.present.contains(&name),
                    Some(&asked) => asked != place::ABSENT,
                    None => by_features,
                },
                view: if attributes & BITS_64 == 0 {
                    VIEW_32
                } else {
                    0
                },
                key_file: if is_file {
                    row.text("KeyPath").into()
                } else {
                    String::new()
                },
                id: row.text("ComponentId").to_uppercase(),
                key_path: row.text("KeyPath").into(),
                attributes,
            };
            components.insert(name, component);
        }
        self.components = components;

        self.files.clear();
        for row in package.rows("File")? {
            if let Some(component) = self.components.get(row.text("Component_")) {
                let path = format!("{}{}", component.folder, long_name(row.text("FileName")));
                self.files.insert(row.text("File").into(), path);
            }
        }
        Ok(())
    }

    /// Changes a folder, and with it the ones inside it.
    pub fn move_folder(&mut self, package: &mut Package, name: &str, path: &str) -> Result {
        self.properties.insert(name.into(), with_slash(path));
        self.computed.remove(name);
        match self.components.is_empty() {
            true => Ok(()),
            false => self.resolve(package),
        }
    }

    fn resolve_folders(&mut self, package: &mut Package) -> Result {
        for name in std::mem::take(&mut self.computed) {
            self.properties.remove(&name);
        }
        let mut places = HashMap::new();
        for row in package.rows("Directory")? {
            let (target, source) = match row.text("DefaultDir").split_once(':') {
                Some((target, source)) => (target, source),
                None => (row.text("DefaultDir"), row.text("DefaultDir")),
            };
            let place = Place {
                parent: row.text("Directory_Parent").into(),
                target: long_name(target).into(),
                source: long_name(source).into(),
            };
            places.insert(row.text("Directory").to_string(), place);
        }
        let mut found = Vec::new();
        for name in places.keys() {
            found.push((name.clone(), self.locate(name, &places, 0)?));
        }
        for (name, (target, source)) in found {
            if self.property(&name).is_none() {
                self.computed.insert(name.clone());
            }
            self.sources.insert(name.clone(), source);
            self.properties.insert(name, target);
        }
        Ok(())
    }

    /// Where a folder is on disk and in the package.
    fn locate(
        &self,
        name: &str,
        places: &HashMap<String, Place>,
        depth: usize,
    ) -> Result<(String, String)> {
        const DEEPEST: usize = 64;
        let found = places.get(name).filter(|_| depth < DEEPEST);
        let place = found.ok_or_else(|| Stop::damaged("Directory"))?;
        let set = self.property(name).map(|path| with_slash(&path));
        if place.parent.is_empty() || place.parent == name {
            let root = set.unwrap_or(with_slash(self.get("ROOTDRIVE")));
            return Ok((root, self.get("SourceDir").into()));
        }
        let (parent, source) = self.locate(&place.parent, places, depth + 1)?;
        let inside = |parent: &str, name: &str| match name {
            "." | "" => parent.to_string(),
            name => format!(r"{parent}{name}\"),
        };
        let target = set.unwrap_or_else(|| inside(&parent, &place.target));
        Ok((target, inside(&source, &place.source)))
    }

    fn choose_features(&mut self, package: &mut Package) -> Result {
        let mut features = HashMap::new();
        for row in package.rows("Feature")? {
            let feature = Feature {
                parent: row.text("Feature_Parent").into(),
                level: row.number("Level").unwrap_or(1),
            };
            features.insert(row.text("Feature").to_string(), feature);
        }
        for row in package.rows("Condition")? {
            if let Some(feature) = features.get_mut(row.text("Feature_"))
                && self.is(row.text("Condition"))
            {
                feature.level = row.number("Level").unwrap_or(1);
            }
        }
        let install_level = self.get("INSTALLLEVEL").parse().unwrap_or(1);
        let named = |list: &str, name: &str| {
            list == "ALL" || list.split(',').any(|other| other.trim() == name)
        };
        let (add, remove) = (self.get("ADDLOCAL"), self.get("REMOVE"));
        let picked = |name: &str, feature: &Feature| {
            let is_there = self.recorded.get(name).copied();
            match self.asked.get(name) {
                Some(&place::UNKNOWN) => return is_there == Some(true),
                Some(&asked) => return feature.level > 0 && asked != place::ABSENT,
                None => {}
            }
            // With level 0 it cannot be installed even on request. What is already installed stays
            // as it was left.
            let by_default = is_there.unwrap_or(add.is_empty() && feature.level <= install_level);
            feature.level > 0 && (by_default || named(add, name)) && !named(remove, name)
        };
        let mut chosen = HashSet::new();
        for (name, feature) in &features {
            if picked(name, feature) {
                chosen.insert(name.clone());
            }
        }
        // Those that contain a manually chosen one go too, and one does not go without its parent.
        if !add.is_empty() || !self.asked.is_empty() {
            let by_hand = |name: &String| named(add, name) || self.asked.contains_key(name);
            let left_out = |name: &String| self.asked.get(name) == Some(&place::ABSENT);
            let asked: Vec<String> = chosen.iter().filter(|one| by_hand(one)).cloned().collect();
            for name in asked {
                let mut at = features.get(&name);
                let has_parent = |f: &&Feature| !f.parent.is_empty() && !left_out(&f.parent);
                while let Some(feature) = at.filter(has_parent) {
                    if !chosen.insert(feature.parent.clone()) {
                        break;
                    }
                    at = features.get(&feature.parent);
                }
            }
        }
        loop {
            let before = chosen.len();
            let kept: HashSet<String> = chosen
                .iter()
                .filter(|name| {
                    let parent = &features[*name].parent;
                    parent.is_empty() || parent == *name || chosen.contains(parent)
                })
                .cloned()
                .collect();
            chosen = kept;
            if chosen.len() == before {
                break;
            }
        }
        self.features = chosen;
        self.known = features;
        Ok(())
    }
}
