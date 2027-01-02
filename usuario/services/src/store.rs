//! How each service is. It is kept where Windows keeps it, in
//! `HKLM\SYSTEM\CurrentControlSet\Services`: this reads it when it opens and, from then on, only
//! this changes it.

use comun::access::{self, Rules};
use comun::nt::integrity;
use comun::service::{NO_CHANGE, kind, right, start};
use ordenes::descriptor::{self, Descriptor, Entry};
use ordenes::manager::Answer;
use ordenes::registry::{self, Key, Path, READ, Value, WRITE};
use ordenes::who::Who;

const ROOT: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";
pub const INVALID_PARAMETER: u32 = 87;
pub const INVALID_OWNER: u32 = 1307;
const NOT_SUPPORTED: u32 = 50;
/// What the kernel loads.
const DRIVERS: u32 = kind::KERNEL | kind::FILE_SYSTEM;

/// What `services.exe` does when a service ends on its own: `SC_ACTION`.
#[derive(Clone, Copy, PartialEq)]
pub struct Action {
    pub kind: u32,
    pub delay: u32,
}

impl Action {
    pub const RESTART: u32 = 1;
    pub const REBOOT: u32 = 2;
    pub const RUN: u32 = 3;
}

#[derive(Clone, Default)]
pub struct Failures {
    /// After how many seconds without failing it starts counting again.
    pub reset: u32,
    pub message: String,
    pub command: String,
    pub actions: Vec<Action>,
}

#[derive(Clone)]
pub struct Settings {
    pub name: String,
    pub display: String,
    pub kind: u32,
    pub start: u32,
    pub severity: u32,
    pub path: String,
    pub group: String,
    /// Those that start with `+` are groups.
    pub dependencies: Vec<String>,
    pub account: String,
    pub description: String,
    pub is_delayed: bool,
    pub failures: Failures,
    /// Whether they also count when it stops with an error.
    pub acts_on_errors: bool,
    pub own_sid: u32,
    pub privileges: Vec<String>,
    /// Who can do what with it, if somebody has changed it.
    pub security: Option<Descriptor>,
}

/// The ones that are a DLL of `svchost.exe`: the group, the DLL and its function.
fn library_of(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match name {
        "RpcEptMapper" => ("RPCSS", "rpcss.dll", "RpcEptMapperMain"),
        _ => return None,
    })
}

/// What `svchost.exe` needs to know about one of them.
fn install_library(name: &str, group: &str, library: &str, main: &str) -> Option<()> {
    const GROUPS: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Svchost";
    let create = |path: &str| Some(Path::parse(path)?.create(READ | WRITE).ok()?.0);
    let own = create(&format!(r"{ROOT}\{name}\Parameters"))?;
    let library = format!(r"%SystemRoot%\System32\{library}");
    let value = registry::text_data(&library);
    own.set("ServiceDll", registry::EXPAND_SZ, &value).ok()?;
    let value = registry::text_data(main);
    own.set("ServiceMain", registry::SZ, &value).ok()?;
    let groups = create(GROUPS)?;
    let known = groups.value(group).ok();
    let mut names = known.map_or(Vec::new(), |value| registry::multi_texts(&value.data));
    if !names.iter().any(|one| one.eq_ignore_ascii_case(name)) {
        names.push(name.into());
        let value = registry::multi_data(names.iter().map(String::as_str));
        groups.set(group, registry::MULTI_SZ, &value).ok()?;
    }
    Some(())
}

/// Those that come with windrost, each one with the first version of this list that has it.
fn own() -> Vec<(u32, Settings)> {
    const NETWORK_ACCOUNT: &str = r"NT AUTHORITY\NetworkService";
    let own = |name, display: &str, description: &str, program: &str| Settings {
        display: display.into(),
        description: description.into(),
        path: format!(r"%SystemRoot%\System32\{program}"),
        start: start::AUTOMATIC,
        ..Settings::new(name)
    };
    vec![
        (
            1,
            own(
                "LanmanWorkstation",
                "Workstation",
                "Uses the shared folders of other computers, with the SMB protocol. If it is \
                 stopped, those connections are not available.",
                "lanman.exe workstation",
            ),
        ),
        (
            1,
            own(
                "LanmanServer",
                "Server",
                "Shares folders of this computer with others, with the SMB protocol. If it is \
                 stopped, nobody can use them.",
                "lanman.exe server",
            ),
        ),
        // The name is that of Windows Update, for whoever looks for it.
        (
            2,
            Settings {
                // If it fails, it is opened again a minute later, however many times it happens.
                failures: Failures {
                    reset: 24 * 60 * 60,
                    actions: vec![Action {
                        kind: Action::RESTART,
                        delay: 60_000,
                    }],
                    ..Failures::default()
                },
                ..own(
                    "wuauserv",
                    "Windrost Update",
                    "Looks for new versions of the apps installed with gestor, and installs them. \
                     If it is stopped, they are not kept up to date.",
                    "windrost-update.exe /servicio",
                )
            },
        ),
        (
            3,
            Settings {
                kind: kind::SHARED,
                account: NETWORK_ACCOUNT.into(),
                group: "COM Infrastructure".into(),
                ..own(
                    "RpcEptMapper",
                    "RPC Endpoint Mapper",
                    "Tells the programs where each interface of remote procedure calls is \
                     attended. Without it, those that do not know it beforehand do not work.",
                    "svchost.exe -k RPCSS",
                )
            },
        ),
        // That of Windows is for the same.
        (
            4,
            Settings {
                failures: Failures {
                    reset: 24 * 60 * 60,
                    actions: vec![Action {
                        kind: Action::RESTART,
                        delay: 1_000,
                    }],
                    ..Failures::default()
                },
                ..own(
                    "TabletInputService",
                    "Touch Screens",
                    "Driver of the touch screens: what the fingers do reaches the programs. If it is \
                     stopped, touching the screen does nothing.",
                    "touchscreen.exe",
                )
            },
        ),
    ]
}

/// Creates, the first time, those that come with windrost. After that, whoever deletes one or changes
/// it has the last word.
pub fn install_own() {
    const CONTROL: &str = r"HKLM\SYSTEM\CurrentControlSet\Control";
    /// Up to which ones have been created.
    const MARK: &str = "OwnServices";
    const LATEST: u32 = 4;
    let Some((key, _)) = Path::parse(CONTROL).and_then(|path| path.create(READ | WRITE).ok())
    else {
        return;
    };
    let known = key.value(MARK).ok();
    let known = known.and_then(|value| registry::number(value.kind, &value.data));
    let known = known.unwrap_or(0);
    let all = own()
        .into_iter()
        .filter(|(since, _)| u64::from(*since) > known);
    for (_, new) in all {
        if new.save().is_err() {
            return;
        }
        if let Some((group, library, main)) = library_of(&new.name)
            && install_library(&new.name, group, library, main).is_none()
        {
            return;
        }
    }
    _ = set_number(&key, MARK, LATEST);
}

/// Who it runs as.
pub const SYSTEM_ACCOUNT: &str = "LocalSystem";

/// What a service of that account can do. What is above the
/// administrators is not given to the programs: it is what protects the keys and the permission
/// that the user gives (see «Security» in `docs/compatibility.md`). `None` if there is no such account.
pub fn level_of(account: &str) -> Option<u32> {
    use comun::nt::integrity::{HIGH, MEDIUM};
    let account = account.to_lowercase();
    let (domain, name) = account.split_once('\\').unwrap_or((".", &account));
    let is_here = [".", "windrost", "mi-os"].contains(&domain);
    match name {
        "localsystem" if is_here => Some(HIGH),
        "system" if domain == "nt authority" => Some(HIGH),
        "localservice" | "local service" | "networkservice" | "network service"
            if domain == "nt authority" =>
        {
            Some(MEDIUM)
        }
        _ if domain == "nt service" => Some(MEDIUM),
        "usuario" if is_here => Some(HIGH),
        _ => None,
    }
}

/// The key and the value with who can use each one.
const SECURITY: &str = "Security";

/// What there is while nobody changes it, as in Windows: the system and the administrators can do
/// everything, and whoever is using the computer and the services can look at it.
fn usual() -> Descriptor {
    const SYSTEM_RIGHTS: u32 = 0x2_01FD;
    let rules = [
        (access::SYSTEM, SYSTEM_RIGHTS),
        (access::ADMINISTRATORS, right::SERVICE[3]),
        (access::INTERACTIVE, right::SERVICE_LOWER),
        (access::SERVICE, right::SERVICE_LOWER),
    ];
    let rule = |(who, rights): (&[u8], u32)| Entry {
        kind: access::ALLOW,
        flags: 0,
        rights,
        who: who.to_vec(),
    };
    Descriptor {
        owner: access::SYSTEM.to_vec(),
        group: access::SYSTEM.to_vec(),
        list: Some(rules.map(rule).into()),
        ..Descriptor::default()
    }
}

impl Settings {
    pub fn descriptor(&self) -> Descriptor {
        self.security.clone().unwrap_or_else(usual)
    }

    /// What someone can do with it.
    pub fn rights(&self, by: &Who) -> u32 {
        let map = |rights| right::map(rights, right::SERVICE);
        let own = self.descriptor();
        let mut granted = match &own.list {
            Some(entries) => {
                let list = descriptor::list(entries);
                let rules = Rules(&list[access::LIST..]);
                access::granted(rules, &own.owner, by.identity(), map)
            }
            None => right::SERVICE[3],
        };
        if by.level >= integrity::HIGH {
            // As with files: an administrator can always take it.
            granted |= right::WRITE_OWNER;
        }
        granted
    }

    /// Changes the parts that are given.
    pub fn protect(&mut self, by: &Who, parts: u32, new: &[u8]) -> Answer {
        const KNOWN: u32 = access::OWNER_PART
            | access::GROUP_PART
            | access::LIST_PART
            | access::PROTECT
            | access::UNPROTECT;
        if parts & !KNOWN != 0 {
            // Nobody would write down who uses it.
            return Err(NOT_SUPPORTED);
        }
        let new = Descriptor::parse(new).ok_or(INVALID_PARAMETER)?;
        let mut own = self.descriptor();
        if parts & access::OWNER_PART != 0 {
            let is_valid =
                !new.owner.is_empty() && (by.level >= integrity::HIGH || new.owner == by.user);
            if !is_valid {
                return Err(INVALID_OWNER);
            }
            own.owner = new.owner;
        }
        if parts & access::GROUP_PART != 0 {
            own.group = new.group;
        }
        if parts & access::LIST_PART != 0 {
            own.list = new.list;
            own.is_protected = new.is_protected;
        }
        self.security = Some(own);
        Ok(())
    }

    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            display: name.into(),
            kind: kind::OWN,
            start: start::DEMAND,
            severity: 1,
            path: String::new(),
            group: String::new(),
            dependencies: Vec::new(),
            account: SYSTEM_ACCOUNT.into(),
            description: String::new(),
            is_delayed: false,
            failures: Failures::default(),
            acts_on_errors: false,
            own_sid: 0,
            privileges: Vec::new(),
            security: None,
        }
    }

    /// Whether it makes sense and can be done here.
    pub fn check(&self) -> Answer {
        const INVALID_ACCOUNT: u32 = 1057;
        const CIRCULAR: u32 = 1059;
        if self.is_driver() {
            let is_valid = [kind::KERNEL, kind::FILE_SYSTEM].contains(&self.kind)
                && self.start <= start::DISABLED
                && self.severity <= 3
                && !self.is_delayed;
            return match (is_valid, self.depends_on(&self.name)) {
                (false, _) => Err(INVALID_PARAMETER),
                (_, true) => Err(CIRCULAR),
                _ => Ok(()),
            };
        }
        let level = level_of(&self.account).ok_or(INVALID_ACCOUNT)?;
        let is_interactive = self.kind & kind::INTERACTIVE != 0;
        if ![kind::OWN, kind::SHARED].contains(&(self.kind & !kind::INTERACTIVE))
            || is_interactive && level != comun::nt::integrity::HIGH
            || !(start::AUTOMATIC..=start::DISABLED).contains(&self.start)
            || self.severity > 3
            || self.path.is_empty()
        {
            return Err(INVALID_PARAMETER);
        }
        match self.depends_on(&self.name) {
            true => Err(CIRCULAR),
            false => Ok(()),
        }
    }

    pub fn is_driver(&self) -> bool {
        self.kind & DRIVERS != 0
    }

    /// Leaves what is given for a driver as Windows keeps it: with its path as the kernel writes
    /// them, and without an account.
    pub fn adapt(&mut self) {
        if !self.is_driver() {
            return;
        }
        self.account.clear();
        let path = self.path.trim().trim_matches('"');
        let has_drive = path.as_bytes().get(1..3) == Some(br":\");
        self.path = match has_drive {
            true => format!(r"\??\{path}"),
            false => path.into(),
        };
    }

    pub fn depends_on(&self, name: &str) -> bool {
        let mut all = self.dependencies.iter();
        all.any(|one| one.eq_ignore_ascii_case(name))
    }

    pub fn save(&self) -> Answer {
        let key = path(&self.name).create(READ | WRITE)?.0;
        for (name, value) in [
            ("Type", self.kind),
            ("Start", self.start),
            ("ErrorControl", self.severity),
        ] {
            set_number(&key, name, value)?;
        }
        or_nothing(&key, "ImagePath", self.path.is_empty(), |key| {
            let data = registry::text_data(&self.path);
            key.set("ImagePath", registry::EXPAND_SZ, &data)
        })?;
        set_text(&key, "DisplayName", &self.display)?;
        for (name, value) in [
            ("ObjectName", &self.account),
            ("Group", &self.group),
            ("Description", &self.description),
        ] {
            or_nothing(&key, name, value.is_empty(), |key| {
                set_text(key, name, value)
            })?;
        }
        let (groups, services): (Vec<_>, Vec<_>) = {
            let all = self.dependencies.iter().map(String::as_str);
            all.partition(|one| one.starts_with('+'))
        };
        let groups: Vec<&str> = groups.iter().map(|group| &group[1..]).collect();
        let privileges = self.privileges.iter().map(String::as_str).collect();
        for (name, list) in [
            ("DependOnService", services),
            ("DependOnGroup", groups),
            ("RequiredPrivileges", privileges),
        ] {
            or_nothing(&key, name, list.is_empty(), |key| {
                key.set(name, registry::MULTI_SZ, &registry::multi_data(list))
            })?;
        }
        for (name, value) in [
            ("DelayedAutostart", self.is_delayed as u32),
            (
                "FailureActionsOnNonCrashFailures",
                self.acts_on_errors as u32,
            ),
            ("ServiceSidType", self.own_sid),
        ] {
            or_nothing(&key, name, value == 0, |key| set_number(key, name, value))?;
        }
        if let Some(security) = &self.security {
            let key = key.create(SECURITY, READ | WRITE)?.0;
            key.set(SECURITY, registry::BINARY, &security.bytes(0))?;
        }
        let failures = &self.failures;
        for (name, value) in [
            ("FailureCommand", &failures.command),
            ("RebootMessage", &failures.message),
        ] {
            or_nothing(&key, name, value.is_empty(), |key| {
                set_text(key, name, value)
            })?;
        }
        let actions = &failures.actions;
        or_nothing(&key, "FailureActions", actions.is_empty(), |key| {
            // As Windows does: the time, two texts that are elsewhere, how many and where they start.
            let numbers = [failures.reset, 0, 0, actions.len() as u32, 20].into_iter();
            let numbers = numbers.chain(actions.iter().flat_map(|one| [one.kind, one.delay]));
            let data: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
            key.set("FailureActions", registry::BINARY, &data)
        })
    }

    /// `None` if it is not a service of those that can be run here.
    fn load(root: &Key, name: &str) -> Option<Self> {
        let key = root.open(name, READ).ok()?;
        let number = |name| {
            let value = key.value(name).ok()?;
            registry::number(value.kind, &value.data).map(|number| number as u32)
        };
        let text = |name| {
            let value = key.value(name).ok()?;
            Some(registry::until_null(&registry::units(&value.data)))
        };
        let list = |name| {
            let read = |value: Value| registry::multi_texts(&value.data);
            key.value(name).map(read).unwrap_or_default()
        };
        let mut new = Self::new(name);
        new.kind = number("Type")?;
        new.path = match new.is_driver() {
            // Without one, it is in the folder of the drivers with its own name.
            true => text("ImagePath").unwrap_or_default(),
            false => text("ImagePath")?,
        };
        new.start = number("Start").unwrap_or(new.start);
        new.severity = number("ErrorControl").unwrap_or(new.severity);
        new.display = text("DisplayName").unwrap_or(new.display);
        new.account = text("ObjectName").unwrap_or(new.account);
        new.group = text("Group").unwrap_or_default();
        new.description = text("Description").unwrap_or_default();
        new.dependencies = list("DependOnService");
        let groups = list("DependOnGroup").into_iter();
        new.dependencies
            .extend(groups.map(|group| format!("+{group}")));
        new.privileges = list("RequiredPrivileges");
        new.is_delayed = number("DelayedAutostart").unwrap_or(0) != 0;
        new.acts_on_errors = number("FailureActionsOnNonCrashFailures").unwrap_or(0) != 0;
        new.own_sid = number("ServiceSidType").unwrap_or(0);
        new.failures = Failures {
            command: text("FailureCommand").unwrap_or_default(),
            message: text("RebootMessage").unwrap_or_default(),
            ..Failures::default()
        };
        if let Ok(value) = key.value("FailureActions") {
            let numbers = value
                .data
                .as_chunks()
                .0
                .iter()
                .map(|one| u32::from_le_bytes(*one));
            let numbers: Vec<u32> = numbers.collect();
            new.failures.reset = numbers.first().copied().unwrap_or(0);
            let actions = numbers.get(5..).unwrap_or_default().as_chunks().0.iter();
            let actions = actions.map(|&[kind, delay]| Action { kind, delay });
            new.failures.actions = actions.collect();
        }
        new.adapt();
        // If what is there makes no sense, it is as if nobody had changed it.
        let security = key.open(SECURITY, READ).and_then(|key| key.value(SECURITY));
        new.security = security
            .ok()
            .and_then(|value| Descriptor::parse(&value.data));
        new.check().is_ok().then_some(new)
    }
}

fn path(name: &str) -> Path {
    // The root is one of those that exist.
    Path::parse(ROOT).expect("it is a path").child(name)
}

fn set_number(key: &Key, name: &str, value: u32) -> Answer {
    key.set(name, registry::DWORD, &value.to_le_bytes())
}

fn set_text(key: &Key, name: &str, value: &str) -> Answer {
    key.set(name, registry::SZ, &registry::text_data(value))
}

/// What is not said is not kept.
fn or_nothing(key: &Key, name: &str, is_nothing: bool, set: impl FnOnce(&Key) -> Answer) -> Answer {
    if !is_nothing {
        return set(key);
    }
    match key.delete_value(name) {
        Err(registry::FILE_NOT_FOUND) => Ok(()),
        result => result,
    }
}

const DELETE_FLAG: &str = "DeleteFlag";

/// It cannot be deleted yet: if the machine is turned off before, it is deleted when it is back.
pub fn mark_deleted(name: &str) -> Answer {
    let key = path(name).open(READ | WRITE)?;
    set_number(&key, DELETE_FLAG, 1)
}

pub fn delete(name: &str) -> Answer {
    registry::delete(&path(name), 0)
}

pub fn load() -> Vec<Settings> {
    let root = Path::parse(ROOT).ok_or(registry::FILE_NOT_FOUND);
    let Ok(root) = root.and_then(|root| root.open(READ)) else {
        return Vec::new();
    };
    let mut names = root.children().unwrap_or_default();
    names.retain(|name| {
        let is_deleted = root
            .open(name, READ)
            .is_ok_and(|key| key.value(DELETE_FLAG).is_ok());
        if is_deleted {
            // If it cannot be, it will be tried again next time.
            _ = delete(name);
        }
        !is_deleted
    });
    names
        .iter()
        .filter_map(|name| Settings::load(&root, name))
        .collect()
}

/// The number that says that it stays as it is.
pub fn changed(new: u32, old: u32) -> u32 {
    if new == NO_CHANGE { old } else { new }
}
