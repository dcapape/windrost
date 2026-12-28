//! Lo que se sabe durante la instalación: las propiedades, dónde va cada carpeta y cada
//! archivo, y qué partes del programa se instalan.

use crate::expression::{self, Scope};
use crate::package::{Package, long_name};
use crate::{Result, Stop};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;

pub struct Component {
    pub folder: String,
    pub chosen: bool,
    /// Vista del registro: la de 32 bits, o la de siempre.
    pub view: u32,
    /// El archivo que lo representa, si es un archivo.
    pub key_file: String,
}

struct Feature {
    parent: String,
    level: i32,
}

struct Place {
    parent: String,
    /// Su nombre en el disco y en el paquete. El segundo es para los archivos sueltos.
    target: String,
    source: String,
}

#[derive(Default)]
pub struct State {
    pub properties: BTreeMap<String, String>,
    pub components: HashMap<String, Component>,
    /// Lo que hay que instalar.
    pub features: HashSet<String>,
    /// La ruta de cada archivo.
    pub files: HashMap<String, String>,
    /// Las carpetas del paquete, acabadas en `\`.
    pub sources: HashMap<String, String>,
    pub machine: bool,
    /// Las propiedades que son carpetas calculadas aquí, y no puestas por nadie.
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
        const UNKNOWN: i64 = -1;
        const ABSENT: i64 = 2;
        const LOCAL: i64 = 3;
        let chosen = match mark {
            '$' => self.components.get(name).map(|found| found.chosen),
            '&' => Some(self.features.contains(name)),
            // Lo que hubiera antes ya se ha quitado.
            _ => return ABSENT,
        };
        match chosen {
            Some(true) => LOCAL,
            Some(false) | None => UNKNOWN,
        }
    }
}

fn with_slash(path: &str) -> String {
    format!("{}\\", path.trim_end_matches(['\\', '/']))
}

/// Las carpetas de Windows, con el nombre que les dan los paquetes.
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
    // Solo para un usuario, cada cosa tiene su sitio en su carpeta.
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
    /// Las propiedades del paquete, las de Windows y, por encima, las de quien lo instala.
    pub fn new(package: &mut Package, given: &[(String, String)], level: &str) -> Result<Self> {
        let mut state = Self::default();
        let mut set = |name: &str, value: &str| {
            state.properties.insert(name.into(), value.into());
        };
        // Lo que contesta Windows 10, que se queda en 8.1 para los paquetes.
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
            &env::var("COMPUTERNAME").unwrap_or("MI-OS".into()),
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
        state.machine = !redirected && (is(&state, "ALLUSERS", "1") || is(&state, "ALLUSERS", "2"));
        match state.machine {
            true => _ = state.properties.insert("ALLUSERS".into(), "1".into()),
            false => _ = state.properties.remove("ALLUSERS"),
        }
        let folders = known_folders(state.machine, redirected);
        for (name, path) in folders {
            let path = with_slash(&path);
            // La línea de órdenes también puede cambiarlas.
            state.properties.entry(name.into()).or_insert(path);
        }
        Ok(state)
    }

    pub fn text(&self, text: &str) -> String {
        expression::text(self, text)
    }

    /// Una que no se entiende no se cumple.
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

    /// Decide qué se instala y dónde. Se repite si alguien cambia una carpeta.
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
            let component = Component {
                folder: self.get(row.text("Directory_")).into(),
                chosen: wanted.contains(&name) && self.is(row.text("Condition")),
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

    /// Cambia una carpeta, y con ella las que tenga dentro.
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

    /// Dónde está una carpeta en el disco y en el paquete.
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
            // Con nivel 0 no se puede instalar ni pidiéndola.
            let by_default = add.is_empty() && feature.level <= install_level;
            feature.level > 0 && (by_default || named(add, name)) && !named(remove, name)
        };
        let mut chosen = HashSet::new();
        for (name, feature) in &features {
            if picked(name, feature) {
                chosen.insert(name.clone());
            }
        }
        // Las que contienen a una elegida a mano también van, y una no va sin la que la tiene.
        if !add.is_empty() {
            for name in chosen.clone() {
                let mut at = features.get(&name);
                while let Some(feature) = at.filter(|f| !f.parent.is_empty()) {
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
        Ok(())
    }
}
