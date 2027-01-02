//! What is known in the registry about what is installed: the properties of each product, its features,
//! where its components are, from where it was installed and its patches. `msiexec` writes it when
//! installing, and the functions that ask about it read it.
//!
//! It is where Windows has it, in `Installer\UserData` and in `Classes\Installer`. What a user
//! installs without the rights of an administrator is whole in their part of the registry. What was
//! installed with them is in that of the computer, also if it is only for a user: whoever has those
//! rights does not look at the other one, because any program could have written it.

use crate::{error, state};
use installer::Answer;
use installer::package::Package;
use installer::state::State;
use installer::validate::is_guid;
use ordenes::elevation::is_elevated;
use ordenes::registry::{self, Path as Key, READ, WRITE};
use std::sync::OnceLock;

const SYSTEM: &str = "S-1-5-18";
const INSTALLER: &str = r"Software\Microsoft\Windows\CurrentVersion\Installer";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// Goes before the parent of a feature that is not installed.
const ABSENT: char = '\u{6}';

/// For whom something is installed.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// For all users.
    pub machine: bool,
    /// Who, if it is only for one.
    pub sid: String,
    /// Installed with the rights of an administrator.
    is_kept: bool,
    /// Where the user has their part of the registry.
    root: String,
}

/// `MSIINSTALLCONTEXT`.
pub mod context {
    pub const USER_MANAGED: u32 = 1;
    pub const USER: u32 = 2;
    pub const MACHINE: u32 = 4;
    pub const ALL: u32 = 7;
}

/// The identifier of whoever runs this.
pub fn own_sid() -> &'static str {
    static SID: OnceLock<String> = OnceLock::new();
    SID.get_or_init(|| {
        let name = std::env::var("USERNAME").unwrap_or_default();
        let Some(sid) = ordenes::accounts::account(&name) else {
            return String::new();
        };
        let mut authority = [0; 8];
        authority[2..].copy_from_slice(&sid[2..8]);
        let mut text = format!("S-{}-{}", sid[0], u64::from_be_bytes(authority));
        for part in sid[8..].as_chunks().0 {
            text += &format!("-{}", u32::from_le_bytes(*part));
        }
        text
    })
}

impl Owner {
    pub fn machine() -> Self {
        Self {
            machine: true,
            sid: String::new(),
            is_kept: true,
            root: "HKLM".into(),
        }
    }

    fn user(is_kept: bool) -> Self {
        Self {
            machine: false,
            sid: own_sid().into(),
            is_kept,
            root: "HKCU".into(),
        }
    }

    /// Of what is installed now: for everyone or not, and with which rights.
    pub fn of(machine: bool, own: bool) -> Self {
        if machine {
            Self::machine()
        } else {
            Self::user(!own)
        }
    }

    /// Both of a user, without the one that cannot be trusted now.
    fn both(user: Self) -> Vec<Self> {
        let kept = Self {
            is_kept: true,
            ..user.clone()
        };
        match is_elevated() {
            true => vec![kept],
            false => vec![user, kept],
        }
    }

    /// Those that something can be of, the one that runs this first.
    pub fn visible() -> Vec<Self> {
        let mut all = Self::both(Self::user(false));
        all.push(Self::machine());
        all
    }

    /// Those that someone asks about: with everyone's identifier, those of all the users.
    pub fn chosen(sid: Option<&str>, context: u32) -> Answer<Vec<Self>> {
        const EVERYONE: &str = "S-1-1-0";
        let wants_users = context & (context::USER | context::USER_MANAGED) != 0;
        if context == 0 || context & !context::ALL != 0 {
            return Err(error::INVALID_PARAMETER);
        }
        let mut owners = Vec::new();
        match sid {
            None => owners.extend(
                wants_users
                    .then(|| Self::both(Self::user(false)))
                    .into_iter()
                    .flatten(),
            ),
            // That of the computer does not have one.
            Some(sid) if sid.eq_ignore_ascii_case(SYSTEM) || !wants_users => {
                return Err(error::INVALID_PARAMETER);
            }
            Some(sid) if sid.eq_ignore_ascii_case(EVERYONE) => {
                let all = children("HKU").into_iter();
                let users = all.filter(|sid| sid.starts_with("S-1-5-21-") && !sid.contains('_'));
                owners.extend(users.flat_map(|sid| Self::both(Self::with_sid(&sid))));
            }
            Some(sid) => owners.extend(Self::both(Self::with_sid(sid))),
        }
        if context & context::MACHINE != 0 {
            owners.push(Self::machine());
        }
        Ok(owners)
    }

    fn with_sid(sid: &str) -> Self {
        match sid.eq_ignore_ascii_case(own_sid()) {
            true => Self::user(false),
            false => Self {
                machine: false,
                sid: sid.into(),
                is_kept: false,
                root: format!(r"HKU\{sid}"),
            },
        }
    }

    pub fn context(&self) -> i32 {
        (if self.machine {
            context::MACHINE
        } else {
            context::USER
        }) as i32
    }

    fn data(&self) -> String {
        let sid = if self.machine { SYSTEM } else { &self.sid };
        let root = if self.is_kept { "HKLM" } else { &self.root };
        format!(r"{root}\{INSTALLER}\UserData\{sid}")
    }

    fn classes(&self) -> String {
        match (self.machine, self.is_kept) {
            (true, _) => r"HKLM\Software\Classes\Installer".into(),
            (_, true) => format!(r"{}\Classes", self.data()),
            _ => format!(r"{}\Software\Microsoft\Installer", self.root),
        }
    }

    fn component(&self, id: &str) -> String {
        format!(r"{}\Components\{}", self.data(), packed(id))
    }

    /// Where the components are that are found by a name.
    fn qualified(&self, category: &str) -> String {
        format!(r"{}\Components\{}", self.classes(), packed(category))
    }

    /// The codes of the components that are installed.
    pub fn components(&self) -> Vec<String> {
        let names = children(&format!(r"{}\Components", self.data())).into_iter();
        names.filter_map(|name| unpacked(&name)).collect()
    }

    /// The products that use a component, with its path in each.
    pub fn clients(&self, component: &str) -> Vec<(String, String)> {
        let all = texts(&self.component(component)).into_iter();
        all.filter_map(|(name, path)| Some((unpacked(&name)?, path)))
            .collect()
    }

    /// What a component of a category says: its name, and the product, the feature, the component and
    /// the text of each one that brings it.
    pub fn qualifiers(&self, category: &str) -> Vec<(String, [String; 4])> {
        let Some(key) = open(&self.qualified(category)) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        for value in key.values().unwrap_or_default() {
            for text in registry::multi_texts(&value.data) {
                let mut parts = text.splitn(4, '\t').map(String::from);
                let parts = [(); 4].map(|()| parts.next().unwrap_or_default());
                all.push((value.name.clone(), parts));
            }
        }
        all
    }

    /// Everything that is installed.
    pub fn products(&self) -> Vec<Product> {
        let codes: Vec<String> = match self.is_of_user_and_kept() {
            true => {
                let names = children(&format!(r"{}\Products", self.data())).into_iter();
                names.filter_map(|name| unpacked(&name)).collect()
            }
            false => children(&format!(r"{}\{UNINSTALL}", self.root)),
        };
        let all = codes.iter().filter(|name| is_guid(&name.to_uppercase()));
        all.filter_map(|code| self.product(code)).collect()
    }

    fn is_of_user_and_kept(&self) -> bool {
        self.is_kept && !self.machine
    }

    /// Only those of a package: the others are also in the list of what can be removed, which is the
    /// same for the two of a user.
    pub fn product(&self, code: &str) -> Option<Product> {
        let product = Product {
            code: code.to_uppercase(),
            owner: self.clone(),
        };
        let is_recorded = |owner: &Self| {
            let code = packed(code);
            !code.is_empty()
                && open(&format!(
                    r"{}\Products\{code}\InstallProperties",
                    owner.data()
                ))
                .is_some()
        };
        let is_it = match self.is_of_user_and_kept() {
            true => is_recorded(self),
            false => {
                let kept = Self {
                    is_kept: true,
                    ..self.clone()
                };
                number(&product.uninstall(), "WindowsInstaller") == Some(1)
                    && (self.machine || !is_recorded(&kept))
            }
        };
        is_it.then_some(product)
    }

    /// Gives to another identifier what was of one.
    pub fn rename(old: &str, new: &str) -> Answer {
        for root in [Self::with_sid(new).root.as_str(), "HKLM"] {
            let all = Key::parse(&format!(r"{root}\{INSTALLER}\UserData"));
            let all = all.and_then(|path| path.open(READ | WRITE).ok());
            // If there is nothing, there is nothing to do.
            if let Some(all) = all
                && all.open(old, READ).is_ok()
            {
                all.rename(old, new)?;
            }
        }
        Ok(())
    }
}

// --- The codes, as they are in the names of the keys ---

const ORDER: [usize; 32] = [
    7, 6, 5, 4, 3, 2, 1, 0, 11, 10, 9, 8, 15, 14, 13, 12, 17, 16, 19, 18, 21, 20, 23, 22, 25, 24,
    27, 26, 29, 28, 31, 30,
];

/// `{12345678-…}` as `87654321…`.
pub fn packed(code: &str) -> String {
    let digits: Vec<char> = code.chars().filter(char::is_ascii_hexdigit).collect();
    match digits.len() {
        32 => ORDER
            .iter()
            .map(|&at| digits[at].to_ascii_uppercase())
            .collect(),
        _ => String::new(),
    }
}

pub fn unpacked(name: &str) -> Option<String> {
    let digits: Vec<char> = name.chars().filter(char::is_ascii_hexdigit).collect();
    if digits.len() != 32 || name.len() != 32 {
        return None;
    }
    let digits: String = ORDER.iter().map(|&at| digits[at]).collect();
    let (a, b, c) = (&digits[..8], &digits[8..12], &digits[12..16]);
    Some(format!("{{{a}-{b}-{c}-{}-{}}}", &digits[16..20], &digits[20..]).to_uppercase())
}

// --- The registry ---

fn open(path: &str) -> Option<registry::Key> {
    Key::parse(path)?.open(READ).ok()
}

fn children(path: &str) -> Vec<String> {
    let found = open(path).and_then(|key| key.children().ok());
    found.unwrap_or_default()
}

fn as_text(value: &registry::Value) -> String {
    match registry::number(value.kind, &value.data) {
        Some(number) => number.to_string(),
        None => registry::until_null(&registry::units(&value.data)),
    }
}

/// The values of a key, all as texts.
fn texts(path: &str) -> Vec<(String, String)> {
    let values = open(path).and_then(|key| key.values().ok());
    let values = values.unwrap_or_default().into_iter();
    values
        .map(|one| (one.name.clone(), as_text(&one)))
        .collect()
}

fn text(path: &str, name: &str) -> Option<String> {
    Some(as_text(&open(path)?.value(name).ok()?))
}

fn number(path: &str, name: &str) -> Option<u32> {
    let value = open(path)?.value(name).ok()?;
    Some(registry::number(value.kind, &value.data)? as u32)
}

fn put(path: &str, values: &[(&str, &str)]) -> Answer {
    let path = Key::parse(path).ok_or(error::INVALID_PARAMETER)?;
    let (key, _) = path.create(READ | WRITE)?;
    for (name, text) in values {
        key.set(name, registry::SZ, &registry::text_data(text))?;
    }
    Ok(())
}

fn delete(path: &str) {
    if let Some(path) = Key::parse(path) {
        let _ = registry::delete(&path, 0);
    }
}

/// Deletes a value, and its key if it had nothing else.
fn delete_value(path: &str, name: &str) {
    let Some(key) = Key::parse(path).and_then(|path| path.open(READ | WRITE).ok()) else {
        return;
    };
    let _ = key.delete_value(name);
    let is_empty = key.values().is_ok_and(|all| all.is_empty())
        && key.children().is_ok_and(|all| all.is_empty());
    drop(key);
    if is_empty {
        delete(path);
    }
}

// --- A product ---

#[derive(Clone)]
pub struct Product {
    pub code: String,
    pub owner: Owner,
}

/// A feature of a product.
pub struct Feature {
    pub name: String,
    pub parent: String,
    pub is_installed: bool,
}

/// Which kind of place something can be installed from.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Network,
    Url,
}

impl Place {
    fn key(self) -> &'static str {
        match self {
            Self::Network => "Net",
            Self::Url => "URL",
        }
    }

    pub fn letter(self) -> char {
        match self {
            Self::Network => 'n',
            Self::Url => 'u',
        }
    }
}

/// From where something is installed: a product, or a patch.
pub struct Sources(String);

impl Product {
    /// The one that whoever runs this sees.
    pub fn find(code: &str) -> Option<Self> {
        let mut owners = Owner::visible().into_iter();
        owners.find_map(|owner| owner.product(code))
    }

    /// With the codes that are given to the functions.
    pub fn known(code: &str) -> Answer<Self> {
        if !is_guid(&code.to_uppercase()) {
            return Err(error::INVALID_PARAMETER);
        }
        Self::find(code).ok_or(error::UNKNOWN_PRODUCT)
    }

    fn uninstall(&self) -> String {
        format!(r"{}\{UNINSTALL}\{}", self.owner.root, self.code)
    }

    fn data(&self) -> String {
        format!(r"{}\Products\{}", self.owner.data(), packed(&self.code))
    }

    fn classes(&self, what: &str) -> String {
        let code = packed(&self.code);
        format!(r"{}\{what}\{code}", self.owner.classes())
    }

    /// One of the properties of `MsiGetProductInfo`. `None` if it is not one of them.
    pub fn property(&self, name: &str) -> Option<String> {
        /// With the name that they have in the registry.
        const KNOWN: [(&str, &str); 26] = [
            ("HelpLink", "HelpLink"),
            ("HelpTelephone", "HelpTelephone"),
            ("InstallDate", "InstallDate"),
            ("InstallLocation", "InstallLocation"),
            ("InstallSource", "InstallSource"),
            ("InstalledLanguage", "Language"),
            ("InstalledProductName", "DisplayName"),
            ("InstanceType", "InstanceType"),
            ("Language", "Language"),
            ("LocalPackage", "LocalPackage"),
            ("PackageCode", "PackageCode"),
            ("PackageName", "PackageName"),
            ("ProductID", "ProductID"),
            ("ProductIcon", "ProductIcon"),
            ("ProductName", "DisplayName"),
            ("Publisher", "Publisher"),
            ("RegCompany", "RegCompany"),
            ("RegOwner", "RegOwner"),
            ("Transforms", "Transforms"),
            ("URLInfoAbout", "URLInfoAbout"),
            ("URLUpdateInfo", "URLUpdateInfo"),
            ("Version", "Version"),
            ("VersionMajor", "VersionMajor"),
            ("VersionMinor", "VersionMinor"),
            ("VersionString", "DisplayVersion"),
            ("AuthorizedLUAApp", "AuthorizedLUAApp"),
        ];
        const NUMBERS: [&str; 5] = [
            "InstanceType",
            "Language",
            "Version",
            "VersionMajor",
            "VersionMinor",
        ];
        match name {
            "AssignmentType" => return Some((self.owner.machine as u32).to_string()),
            // It is installed: here nothing is only advertised.
            "State" | "ProductState" => return Some(state::DEFAULT.to_string()),
            _ => {}
        }
        let (_, kept) = KNOWN.into_iter().find(|(known, _)| *known == name)?;
        let found = text(&format!(r"{}\InstallProperties", self.data()), kept);
        // What is done depends on these, and the other place may be of anyone.
        let is_followed = ["LocalPackage", "Transforms"].contains(&kept);
        let found = found.or_else(|| text(&self.uninstall(), kept).filter(|_| !is_followed));
        let nothing = || match NUMBERS.contains(&kept) {
            true => "0".into(),
            false => String::new(),
        };
        Some(found.unwrap_or_else(nothing))
    }

    pub fn get(&self, name: &str) -> String {
        self.property(name).unwrap_or_default()
    }

    /// Those that were chosen when installing it.
    pub fn folders(&self) -> String {
        let path = format!(r"{}\InstallProperties", self.data());
        text(&path, "Folders").unwrap_or_default()
    }

    /// Who uses it, and with which number.
    pub fn register(&self, user: &str, company: &str, number: Option<&str>) -> Answer {
        let path = format!(r"{}\InstallProperties", self.data());
        put(&path, &[("RegOwner", user), ("RegCompany", company)])?;
        number.map_or(Ok(()), |number| put(&path, &[("ProductID", number)]))
    }

    pub fn features(&self) -> Vec<Feature> {
        let all = texts(&self.classes("Features")).into_iter();
        let feature = |(name, parent): (String, String)| Feature {
            name,
            is_installed: !parent.starts_with(ABSENT),
            parent: parent.trim_start_matches(ABSENT).into(),
        };
        all.map(feature).collect()
    }

    /// `INSTALLSTATE`, or `None` if it does not have that one.
    pub fn feature(&self, name: &str) -> Option<i32> {
        let all = self.features().into_iter();
        let mut found = all.filter(|feature| feature.name == name);
        let is_installed = found.next()?.is_installed;
        Some(if is_installed {
            state::LOCAL
        } else {
            state::ABSENT
        })
    }

    /// How many times a feature has been used, and the last day, as MS-DOS writes them.
    pub fn usage(&self, feature: &str) -> (u32, u16) {
        let both = number(&format!(r"{}\Usage", self.data()), feature).unwrap_or(0);
        (both & 0xFFFF, (both >> 16) as u16)
    }

    pub fn use_feature(&self, feature: &str, day: u16) -> Answer {
        let count = (self.usage(feature).0 + 1).min(0xFFFF);
        let path = Key::parse(&format!(r"{}\Usage", self.data()));
        let path = path.ok_or(error::BAD_CONFIGURATION)?;
        let (key, _) = path.create(READ | WRITE)?;
        let both = count | u32::from(day) << 16;
        key.set(feature, registry::DWORD, &both.to_le_bytes())
    }

    /// Where a component is, which may be a key of the registry (`02:\Software\…`).
    pub fn component(&self, id: &str) -> Option<String> {
        text(&self.owner.component(id), &packed(&self.code))
    }

    pub fn sources(&self) -> Sources {
        Sources(format!(r"{}\SourceList", self.classes("Products")))
    }

    pub fn patches(&self) -> Vec<Patch> {
        let all = children(&format!(r"{}\Patches", self.data())).into_iter();
        let codes = all.filter_map(|name| unpacked(&name));
        let mut patches: Vec<Patch> = codes.map(|code| self.patch(&code)).collect();
        // In the order in which they were applied.
        patches.sort_by_key(|patch| patch.get("Order").parse::<u32>().unwrap_or(0));
        patches
    }

    fn patch(&self, code: &str) -> Patch {
        Patch {
            path: format!(r"{}\Patches\{}", self.data(), packed(code)),
            code: code.into(),
        }
    }

    /// Notes down what a package has just installed.
    pub fn save(&self, package: &mut Package, state: &State, facts: &[(&str, &str)]) -> Answer {
        let properties = format!(r"{}\InstallProperties", self.data());
        let before = text(&properties, "Components").unwrap_or_default();
        put(&properties, facts)?;
        // The features, and the components that are really there.
        let features = self.classes("Features");
        delete(&features);
        put(&features, &[])?;
        for (name, feature) in &state.known {
            let parent = match feature.parent == *name {
                true => "",
                false => &feature.parent,
            };
            let parent = match state.features.contains(name) {
                true => parent.to_string(),
                false => format!("{ABSENT}{parent}"),
            };
            put(&features, &[(name, &parent)])?;
        }
        let own = packed(&self.code);
        let mut installed = Vec::new();
        for component in state.components.values().filter(|one| one.chosen) {
            if component.id.is_empty() {
                continue;
            }
            let path = key_path(package, state, component);
            put(&self.owner.component(&component.id), &[(&own, &path)])?;
            installed.push(packed(&component.id));
        }
        for old in before.split(';').filter(|one| !one.is_empty()) {
            if !installed.iter().any(|one| one == old) {
                let path = format!(r"{}\Components\{old}", self.owner.data());
                delete_value(&path, &own);
            }
        }
        put(&properties, &[("Components", &installed.join(";"))])?;
        self.publish(package, state)?;
        let family = state.get("UpgradeCode");
        if is_guid(&family.to_uppercase()) {
            let path = format!(r"{}\UpgradeCodes\{}", self.owner.classes(), packed(family));
            put(&path, &[(&own, "")])?;
        }
        Ok(())
    }

    /// The components that are found by a name, which are in the table `PublishComponent`.
    fn publish(&self, package: &mut Package, state: &State) -> Answer {
        let rows = package.rows("PublishComponent");
        for row in rows.map_err(|stop| stop.code)? {
            let Some(component) = state.components.get(row.text("Component_")) else {
                continue;
            };
            if !component.chosen || !state.features.contains(row.text("Feature_")) {
                continue;
            }
            let category = row.text("ComponentId");
            let text = state.text(row.text("AppData"));
            let parts = [&self.code, row.text("Feature_"), &component.id, &text];
            self.unpublish(category);
            let path = Key::parse(&self.owner.qualified(category));
            let (key, _) = path.ok_or(error::INVALID_DATA)?.create(READ | WRITE)?;
            let name = row.text("Qualifier");
            let old = key
                .value(name)
                .ok()
                .map(|old| registry::multi_texts(&old.data));
            let mut all = old.unwrap_or_default();
            all.push(parts.join("\t"));
            let data = registry::multi_data(all.iter().map(String::as_str));
            key.set(name, registry::MULTI_SZ, &data)?;
        }
        Ok(())
    }

    /// Takes its own out of a category.
    fn unpublish(&self, category: &str) {
        let path = self.owner.qualified(category);
        let Some(key) = Key::parse(&path).and_then(|path| path.open(READ | WRITE).ok()) else {
            return;
        };
        for value in key.values().unwrap_or_default() {
            let all = registry::multi_texts(&value.data);
            let own = format!("{}\t", self.code);
            let rest: Vec<&str> = all
                .iter()
                .map(String::as_str)
                .filter(|one| !one.starts_with(&own))
                .collect();
            if rest.is_empty() {
                let _ = key.delete_value(&value.name);
            } else if rest.len() < all.len() {
                let data = registry::multi_data(rest);
                let _ = key.set(&value.name, registry::MULTI_SZ, &data);
            }
        }
    }

    pub fn forget(&self) {
        let own = packed(&self.code);
        let properties = format!(r"{}\InstallProperties", self.data());
        let components = text(&properties, "Components").unwrap_or_default();
        for component in components.split(';').filter(|one| !one.is_empty()) {
            delete_value(
                &format!(r"{}\Components\{component}", self.owner.data()),
                &own,
            );
        }
        let classes = self.owner.classes();
        for category in children(&format!(r"{classes}\Components")) {
            if let Some(category) = unpacked(&category) {
                self.unpublish(&category);
            }
        }
        for family in children(&format!(r"{classes}\UpgradeCodes")) {
            delete_value(&format!(r"{classes}\UpgradeCodes\{family}"), &own);
        }
        for path in [
            self.data(),
            self.classes("Features"),
            self.classes("Products"),
        ] {
            delete(&path);
        }
    }

    pub fn drop_patch(&self, code: &str) {
        delete(&self.patch(code).path);
    }

    /// Notes one down, after the others. What it had before is replaced.
    pub fn add_patch(&self, code: &str, facts: &[(&str, &str)]) -> Answer {
        let order = self.patches().len().to_string();
        let patch = self.patch(code);
        put(&patch.path, &[("Order", &order)])?;
        put(&patch.path, facts)
    }
}

/// What says whether a component is there.
fn key_path(
    package: &mut Package,
    state: &State,
    component: &installer::state::Component,
) -> String {
    const REGISTRY: i32 = 0x4;
    const BITS_64: i32 = 0x100;
    if component.attributes & REGISTRY == 0 {
        let file = state.files.get(&component.key_file);
        return file.unwrap_or(&component.folder).clone();
    }
    let rows = package.rows("Registry").unwrap_or_default();
    let mut rows = rows.iter();
    let Some(row) = rows.find(|row| row.text("Registry") == component.key_path) else {
        return component.folder.clone();
    };
    // The root, and in front a two if it is that of 64 bits.
    let root = match row.number("Root") {
        Some(-1) if state.machine => 2,
        Some(-1) | None => 1,
        Some(root) => root,
    };
    let view = if component.attributes & BITS_64 != 0 {
        2
    } else {
        0
    };
    let (key, name) = (state.text(row.text("Key")), state.text(row.text("Name")));
    format!(r"{view}{root}:\{key}\{name}")
}

// --- From where ---

impl Sources {
    /// That of a patch.
    pub fn of_patch(product: &Product, patch: &Patch) -> Self {
        let _ = product;
        Self(format!(r"{}\SourceList", patch.path))
    }

    fn place(&self, place: Place) -> String {
        format!(r"{}\{}", self.0, place.key())
    }

    /// In the order in which they are tried.
    pub fn list(&self, place: Place) -> Vec<String> {
        let mut all: Vec<(u32, String)> = texts(&self.place(place))
            .into_iter()
            .filter_map(|(name, path)| Some((name.parse().ok()?, path)))
            .collect();
        all.sort();
        all.into_iter().map(|(_, path)| path).collect()
    }

    pub fn set_list(&self, place: Place, all: &[String]) -> Answer {
        let path = self.place(place);
        delete(&path);
        for (number, source) in (1..).zip(all) {
            put(&path, &[(&number.to_string(), source)])?;
        }
        Ok(())
    }

    /// Adds one, at the end or, with a number, in that place, which counts from one.
    pub fn add(&self, place: Place, source: &str, at: usize) -> Answer {
        let source = with_end(place, source);
        let mut all = self.list(place);
        all.retain(|one| !one.eq_ignore_ascii_case(&source));
        let at = match at {
            0 => all.len(),
            at => (at - 1).min(all.len()),
        };
        all.insert(at, source);
        self.set_list(place, &all)
    }

    pub fn remove(&self, place: Place, source: &str) -> Answer {
        let source = with_end(place, source);
        let mut all = self.list(place);
        all.retain(|one| !one.eq_ignore_ascii_case(&source));
        self.set_list(place, &all)
    }

    /// The last one that was used: its letter and its path.
    pub fn last(&self) -> Option<(char, String)> {
        let text = text(&self.0, "LastUsedSource")?;
        let mut parts = text.splitn(3, ';');
        let kind = parts.next()?.chars().next()?;
        Some((kind, parts.nth(1)?.into()))
    }

    pub fn set_last(&self, place: Place, source: &str) -> Answer {
        let source = with_end(place, source);
        let all = self.list(place);
        let at = all.iter().position(|one| one.eq_ignore_ascii_case(&source));
        let at = match at {
            Some(at) => at,
            None => {
                self.add(place, &source, 0)?;
                all.len()
            }
        };
        let text = format!("{};{};{source}", place.letter(), at + 1);
        put(&self.0, &[("LastUsedSource", &text)])
    }

    pub fn forget_last(&self) -> Answer {
        put(&self.0, &[("LastUsedSource", "")])
    }

    pub fn package_name(&self) -> Option<String> {
        text(&self.0, "PackageName")
    }

    pub fn set_package_name(&self, name: &str) -> Answer {
        put(&self.0, &[("PackageName", name)])
    }

    fn media(&self) -> String {
        format!(r"{}\Media", self.0)
    }

    pub fn media_text(&self, name: &str) -> Option<String> {
        text(&self.media(), name)
    }

    pub fn set_media_text(&self, name: &str, value: &str) -> Answer {
        put(&self.media(), &[(name, value)])
    }

    /// The number of each disk, with its label and what is asked to insert it.
    pub fn disks(&self) -> Vec<(u32, String, String)> {
        let all = texts(&self.media()).into_iter();
        let mut disks: Vec<_> = all
            .filter_map(|(name, text)| {
                let (label, prompt) = text.split_once(';').unwrap_or((&text, ""));
                Some((name.parse().ok()?, label.into(), prompt.into()))
            })
            .collect();
        disks.sort();
        disks
    }

    pub fn add_disk(&self, number: u32, label: &str, prompt: &str) -> Answer {
        self.set_media_text(&number.to_string(), &format!("{label};{prompt}"))
    }

    pub fn remove_disk(&self, number: u32) {
        delete_value(&self.media(), &number.to_string());
    }

    /// Where the package can be found now, if it is anywhere.
    pub fn find_package(&self) -> Option<String> {
        let name = self.package_name()?;
        let last = self.last().filter(|(kind, _)| *kind == 'n');
        let last = last.into_iter().map(|(_, path)| path);
        let mut all = last.chain(self.list(Place::Network));
        all.find_map(|folder| {
            let path = format!("{folder}{name}");
            std::path::Path::new(&path).is_file().then_some(path)
        })
    }
}

fn with_end(place: Place, source: &str) -> String {
    let end = match place {
        Place::Network => '\\',
        Place::Url => '/',
    };
    format!("{}{end}", source.trim_end_matches(['\\', '/']))
}

// --- The patches of a product ---

pub struct Patch {
    pub code: String,
    path: String,
}

impl Patch {
    pub fn get(&self, name: &str) -> String {
        text(&self.path, name).unwrap_or_default()
    }

    pub fn property(&self, name: &str) -> Option<String> {
        const KNOWN: [&str; 8] = [
            "DisplayName",
            "InstallDate",
            "LUAEnabled",
            "LocalPackage",
            "MoreInfoURL",
            "State",
            "Transforms",
            "Uninstallable",
        ];
        KNOWN.contains(&name).then(|| self.get(name))
    }
}
