//! How each service is. It is kept where Windows keeps it, in
//! `HKLM\SYSTEM\CurrentControlSet\Services`: this reads it when it opens and, from then on, only
//! this changes it.

use comun::service::{NO_CHANGE, kind, start};
use ordenes::manager::Answer;
use ordenes::registry::{self, Key, Path, READ, Value, WRITE};

const ROOT: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";
const INVALID_PARAMETER: u32 = 87;
const NOT_SUPPORTED: u32 = 50;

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
}

/// Who it runs as.
pub const SYSTEM_ACCOUNT: &str = "LocalSystem";

/// What a service of that account can do. There is only one user, and what is above the
/// administrators is not given to the programs: it is what protects the keys and the permission
/// that the user gives (see «Security» in `docs/compatibility.md`). `None` if there is no such account.
pub fn level_of(account: &str) -> Option<u32> {
    use comun::nt::integrity::{HIGH, MEDIUM};
    let account = account.to_lowercase();
    let (domain, name) = account.split_once('\\').unwrap_or((".", &account));
    let is_here = [".", "mi-os"].contains(&domain);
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

impl Settings {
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
        }
    }

    /// Whether it makes sense and can be done here.
    pub fn check(&self) -> Answer {
        const INVALID_ACCOUNT: u32 = 1057;
        const CIRCULAR: u32 = 1059;
        if self.kind & (kind::KERNEL | kind::FILE_SYSTEM) != 0 {
            // The programs do not reach the kernel.
            return Err(NOT_SUPPORTED);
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
        key.set(
            "ImagePath",
            registry::EXPAND_SZ,
            &registry::text_data(&self.path),
        )?;
        set_text(&key, "DisplayName", &self.display)?;
        set_text(&key, "ObjectName", &self.account)?;
        for (name, value) in [("Group", &self.group), ("Description", &self.description)] {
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
        new.path = text("ImagePath")?;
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
