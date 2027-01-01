//! The firewall, for `netsh.exe` and `firewall.exe`: reading its rules and changing them. The
//! kernel is the one that applies them and keeps them.

pub mod text;

use crate::network::{self, function};
use crate::{Result, either, failure};
use comun::firewall::{self, Blocked, HAS_CHANGED, MOST_RULES, Policy, Rule};
use comun::nt::{Status, network::IS_PRIVATE};
use std::ffi::c_void;
use std::mem::transmute;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        path: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

/// What is chosen, all together.
#[derive(Clone)]
pub struct Rules {
    pub policy: Policy,
    pub all: Vec<Rule>,
}

fn explain(status: Status) -> crate::Failure {
    let why = match status {
        HAS_CHANGED => either!(
            "Otro programa acaba de cambiar las reglas. Vuelve a intentarlo.",
            "Another program has just changed the rules. Try again."
        )
        .into(),
        Status::NETWORK_UNREACHABLE => {
            either!("La red no está en marcha.", "The network is not running.").into()
        }
        Status::INVALID_PARAMETER => either!(
            "El firewall no admite esa regla.",
            "The firewall does not accept that rule."
        )
        .into(),
        Status::ACCESS_DENIED => either!(
            "Para cambiar el firewall hacen falta permisos de administrador.",
            "Changing the firewall takes the rights of an administrator."
        )
        .into(),
        Status(code) => either!(
            format!("El firewall ha fallado: {code:#x}."),
            format!("The firewall has failed: {code:#x}.")
        ),
    };
    failure(1, why)
}

/// Calls something that says how much it needs until it fits. The records are of plain numbers.
fn gather<T>(mut ask: impl FnMut(*mut T, u32, &mut u32) -> Status) -> Result<Vec<T>> {
    let mut all: Vec<T> = Vec::new();
    let mut needed = 0;
    loop {
        let room = all.capacity() * size_of::<T>();
        match ask(all.as_mut_ptr(), room as u32, &mut needed) {
            // There may be more of them between one and the next.
            Status::INFO_LENGTH_MISMATCH => all.reserve(needed as usize / size_of::<T>() + 8),
            Status::SUCCESS => break,
            error => return Err(explain(error)),
        }
    }
    // SAFETY: that is what has been written, and any number is valid in the records.
    unsafe { all.set_len(needed as usize / size_of::<T>()) };
    Ok(all)
}

fn query<T>(what: u32) -> Result<Vec<T>> {
    type Query = extern "system" fn(u32, *mut c_void, u32, *mut u32) -> Status;
    let query = function(c"ntdll.dll", c"NtQueryFirewall")?;
    // SAFETY: it is the signature that `ntdll.dll` gives it.
    let query: Query = unsafe { transmute(query) };
    gather(|data: *mut T, room, needed| query(what, data.cast(), room, needed))
}

const POLICY: usize = size_of::<Policy>() / 4;
const RULE: usize = size_of::<Rule>() / 4;

pub fn load() -> Result<Rules> {
    let numbers: Vec<u32> = query(firewall::POLICY)?;
    let Some((policy, rules)) = numbers.split_first_chunk::<POLICY>() else {
        return Err(failure(
            1,
            either!(
                "El firewall no ha contestado bien.",
                "The firewall has not answered properly."
            ),
        ));
    };
    // SAFETY: both are made of numbers, without gaps, and any number is valid.
    unsafe {
        let rules = rules.as_chunks::<RULE>().0.iter();
        Ok(Rules {
            policy: transmute::<[u32; POLICY], Policy>(*policy),
            all: rules
                .map(|rule| transmute::<[u32; RULE], Rule>(*rule))
                .collect(),
        })
    }
}

/// The place of the kind of network in which the computer is. Without a card, that of the public ones.
pub fn current_profile() -> Result<usize> {
    let found = network::information()?;
    let is_private = found.is_some_and(|found| found.flags & IS_PRIVATE != 0);
    Ok(match is_private {
        true => firewall::PRIVATE,
        false => firewall::PUBLIC,
    })
}

/// What has not been let through lately, the newest first.
pub fn blocked() -> Result<Vec<Blocked>> {
    query(firewall::BLOCKED)
}

/// The path of a program that is running. Empty if it no longer is.
pub fn program_of(process: u64) -> String {
    const LIMITED: u32 = 0x1000;
    let mut path = [0; 1024];
    let mut size = path.len() as u32;
    // SAFETY: the size is that of the text, and the handle is from here.
    unsafe {
        let handle = OpenProcess(LIMITED, 0, process as u32);
        if handle.is_null() {
            return String::new();
        }
        let done = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        match done {
            0 => String::new(),
            _ => String::from_utf16_lossy(&path[..size as usize]),
        }
    }
}

impl Rules {
    /// Uses them from now on, and also after restarting. They have to come from the last `load`.
    fn send(&self) -> Result<Status> {
        let set = function(c"ntdll.dll", c"NtSetFirewall")?;
        // SAFETY: it is the signature that `ntdll.dll` gives it.
        let set: extern "system" fn(*const u32, u32) -> Status = unsafe { transmute(set) };
        // SAFETY: both are made of numbers, without gaps.
        let numbers: Vec<u32> = unsafe {
            let rules = self.all.iter();
            transmute::<Policy, [u32; POLICY]>(self.policy)
                .into_iter()
                .chain(rules.flat_map(|rule| transmute::<Rule, [u32; RULE]>(*rule)))
                .collect()
        };
        Ok(set(numbers.as_ptr(), (numbers.len() * 4) as u32))
    }

    /// Back to those of a new disk.
    pub fn reset(&mut self) {
        let version = self.policy.version;
        self.policy = Policy {
            version,
            ..Policy::INITIAL
        };
        self.all = Rule::initial().to_vec();
    }
}

/// Changes something of what there is. If someone else changes it at the same time, `edit` is called
/// again with what there is then.
pub fn change<T>(mut edit: impl FnMut(&mut Rules) -> Result<T>) -> Result<T> {
    const ATTEMPTS: usize = 5;
    let mut last = HAS_CHANGED;
    for _ in 0..ATTEMPTS {
        let mut rules = load()?;
        let result = edit(&mut rules)?;
        if rules.all.len() > MOST_RULES {
            let why = either!(
                format!("No caben más de {MOST_RULES} reglas."),
                format!("There is no room for more than {MOST_RULES} rules.")
            );
            return Err(failure(1, why));
        }
        last = rules.send()?;
        match last {
            Status::SUCCESS => return Ok(result),
            HAS_CHANGED => {}
            _ => break,
        }
    }
    Err(explain(last))
}

/// A text of a rule.
pub fn written(units: &[u16]) -> String {
    firewall::letters(units).collect()
}

pub fn set_name(rule: &mut Rule, name: &str) -> Result {
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_control) || !firewall::put(&mut rule.name, name) {
        return Err(failure(
            1,
            either!(
                "La regla necesita un nombre de 127 letras como mucho.",
                "The rule needs a name of 127 letters at most."
            ),
        ));
    }
    Ok(())
}

/// The whole path, or nothing if it is for all of them.
pub fn set_program(rule: &mut Rule, path: &str) -> Result {
    let path = path.trim().trim_matches('"').replace('/', "\\");
    let path = match path.to_lowercase().as_str() {
        "any" | "cualquiera" => String::new(),
        _ => path,
    };
    let is_whole = path.get(1..3) == Some(r":\") || path.starts_with(r"\\");
    if !path.is_empty() && !is_whole {
        let why = either!(
            format!(r"«{path}» no es la ruta entera de un programa, como C:\carpeta\programa.exe."),
            format!(r"“{path}” is not the whole path of a program, such as C:\folder\program.exe.")
        );
        return Err(failure(1, why));
    }
    if !firewall::put(&mut rule.program, &path) {
        return Err(failure(
            1,
            either!(
                "La ruta del programa es demasiado larga.",
                "The path of the program is too long."
            ),
        ));
    }
    Ok(())
}
