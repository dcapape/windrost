//! What is noted in the security log about the files and the keys. Their lists say what is wanted of
//! each one, and the policy, which is for the whole computer, whether anything is written. At first
//! nothing is, as in Windows.
//!
//! The kernel tells what is done with the files, and also what each program says that it does with
//! the keys: in that case it is looked at whether the list of the key asks for it.

use crate::events;
use comun::audit::{self, CHOSEN, FAILURE, HANDLES, Noted, Policy, SUCCESS, kind, noted, place};
use comun::nt::{Status, integrity, security::NEXT_NOTE};
use comun::redirector::{MOST_DATA, Plain, Request};
use ordenes::events::messages::{AUDITING, CLEARED};
use ordenes::events::{AUDIT_FAILURE, AUDIT_SUCCESS, Event, SECURITY, level};
use ordenes::line::function;
use ordenes::manager::{Answer, Reader};
use ordenes::registry::{self, Path, READ, WRITE, wide};
use ordenes::sign_in::name_of;
use ordenes::who::{Who, session_user, sid_text};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError};

const INVALID_PARAMETER: u32 = 87;

static POLICY: Mutex<Option<Policy>> = Mutex::new(None);

fn key() -> Option<Path> {
    Path::parse(&format!(r"HKLM\{}", audit::POLICY_KEY))
}

pub fn policy() -> Policy {
    let mut policy = POLICY.lock().unwrap_or_else(PoisonError::into_inner);
    *policy.get_or_insert_with(|| {
        let key = key().and_then(|key| key.open(READ).ok());
        CHOSEN.map(|name| {
            let value = key.as_ref().and_then(|key| key.value(name).ok());
            let bits = value.and_then(|value| registry::number(value.kind, &value.data));
            bits.unwrap_or(0) as u32 & (SUCCESS | FAILURE)
        })
    })
}

pub fn set_policy(new: Policy, client: u32, process: u32) -> Answer {
    if new.iter().any(|bits| *bits > SUCCESS | FAILURE) {
        return Err(INVALID_PARAMETER);
    }
    let old = policy();
    let (key, _) = key().ok_or(INVALID_PARAMETER)?.create(WRITE)?;
    for (at, name) in CHOSEN.into_iter().enumerate() {
        if old[at] == new[at] {
            continue;
        }
        key.set(name, registry::DWORD, &new[at].to_le_bytes())?;
        POLICY
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(old)[at] = new[at];
        policy_changed(at, old[at], new[at], [client, process]);
    }
    Ok(())
}

/// This one is always noted, even if nothing else is.
fn policy_changed(at: usize, old: u32, new: u32, [client, process]: [u32; 2]) {
    const OBJECT_ACCESS: &str = "%%8274";
    /// Those that Windows has for each one of `CHOSEN`.
    const IDS: [u32; CHOSEN.len()] = [12800, 12801, 12807];
    let all = audit::CATEGORIES.iter().flat_map(|category| category.all);
    let is_this = |noted| matches!(noted, Noted::Chosen(name) if name == CHOSEN[at]);
    let number = all
        .into_iter()
        .find(|one| is_this(one.noted))
        .map_or(0, |one| one.number);
    // In the order in which Windows says them.
    let changes = [
        (SUCCESS, false, "%%8448"),
        (SUCCESS, true, "%%8449"),
        (FAILURE, false, "%%8450"),
        (FAILURE, true, "%%8451"),
    ];
    let changes = changes
        .iter()
        .filter(|(bit, is_added, _)| old & bit != new & bit && (new & bit != 0) == *is_added);
    let changes: Vec<&str> = changes.map(|one| one.2).collect();
    let mut data = subject(client, process);
    data.extend([
        ("CategoryId", OBJECT_ACCESS.into()),
        ("SubcategoryId", format!("%%{}", IDS[at])),
        (
            "SubcategoryGuid",
            format!("{{0cce92{number:02x}-69ae-11d9-bed3-505054503030}}"),
        ),
        ("AuditPolicyChanges", changes.join(", ")),
    ]);
    write(4719, true, data);
}

type Data = Vec<(&'static str, String)>;

/// Who has done it. If its program has already ended, it is taken for whoever has signed in.
fn subject(client: u32, process: u32) -> Data {
    const SYSTEM_SESSION: &str = "0x3e7";
    // Nothing distinguishes one session from another: there is only one.
    const SESSION: &str = "0x1";
    let variable = |name, usual: &str| std::env::var(name).unwrap_or_else(|_| usual.into());
    let computer = variable("COMPUTERNAME", "WINDROST");
    let (sid, name, domain, session) = match client >= integrity::SYSTEM {
        true => (
            "S-1-5-18".into(),
            format!("{computer}$"),
            "WORKGROUP".into(),
            SYSTEM_SESSION,
        ),
        false => {
            let user =
                crate::native::who_of(process, client).map_or_else(session_user, |who| who.user);
            (
                sid_text(&user),
                name_of(&user).unwrap_or_else(|| "usuario".into()),
                computer,
                SESSION,
            )
        }
    };
    vec![
        ("SubjectUserSid", sid),
        ("SubjectUserName", name),
        ("SubjectDomainName", domain),
        ("SubjectLogonId", session.into()),
    ]
}

fn write(id: u16, is_success: bool, data: Data) {
    let keywords = if is_success {
        AUDIT_SUCCESS
    } else {
        AUDIT_FAILURE
    };
    let data = data.into_iter().map(|(name, value)| (name.into(), value));
    events::add(Event {
        channel: SECURITY.into(),
        provider: AUDITING.into(),
        id,
        level: level::INFORMATION,
        keywords,
        process: std::process::id(),
        data: data.collect(),
        ..Event::default()
    });
}

/// Something that a program has done with a file or a key.
struct Use<'a> {
    client: u32,
    process: u64,
    program: &'a str,
    /// `File` or `Key`.
    what: &'static str,
    path: &'a str,
    handle: u64,
    rights: u32,
}

/// The rights, with the numbers of the texts that Windows has for them.
fn list_of(what: &str, rights: u32) -> String {
    const COMMON: u32 = 1537;
    let (first, count) = match what {
        "Key" => (4432, 6),
        _ => (4416, 9),
    };
    let own = (0..count).map(|bit| (1 << bit, first + bit));
    // Deleting, reading the permissions, changing them, the owner, waiting for it and the audit.
    let common = (0..5).map(|bit| (0x1_0000 << bit, COMMON + bit));
    let all = own.chain(common).chain([(0x100_0000, COMMON + 5)]);
    let all = all.filter(|(bit, _)| rights & bit != 0);
    // Each one in its line, also the last one.
    all.map(|(_, number)| format!("%%{number}\r\n\t\t\t\t"))
        .collect()
}

/// Whether the asking for handles itself is noted, when it goes well or when it does not.
fn notes_handle(bit: u32) -> bool {
    policy()[place(HANDLES)] & bit != 0
}

impl Use<'_> {
    fn program(&self) -> Data {
        vec![
            ("ProcessId", format!("{:#x}", self.process)),
            ("ProcessName", self.program.into()),
        ]
    }

    fn handle(&self) -> (&'static str, String) {
        ("HandleId", format!("{:#x}", self.handle))
    }

    fn object(&self) -> Data {
        let mut data = subject(self.client, self.process as u32);
        data.extend([
            ("ObjectServer", "Security".into()),
            ("ObjectType", self.what.into()),
            ("ObjectName", self.path.into()),
            self.handle(),
        ]);
        data
    }

    fn used(&self) {
        if notes_handle(SUCCESS) {
            self.asked(true);
        }
        let mut data = self.object();
        data.push(("AccessList", list_of(self.what, self.rights)));
        data.push(("AccessMask", format!("{:#x}", self.rights)));
        data.extend(self.program());
        data.push(("ResourceAttributes", "-".into()));
        write(4663, true, data);
    }

    fn denied(&self) {
        if notes_handle(FAILURE) {
            self.asked(false);
        }
    }

    /// Someone has asked for a handle to it. They also say when it is closed: that is not noted here.
    fn asked(&self, is_let: bool) {
        const NOTHING: &str = "{00000000-0000-0000-0000-000000000000}";
        let mut data = self.object();
        data.extend([
            ("TransactionId", NOTHING.into()),
            ("AccessList", list_of(self.what, self.rights)),
            ("AccessReason", "-".into()),
            ("AccessMask", format!("{:#x}", self.rights)),
            ("PrivilegeList", "-".into()),
            ("RestrictedSidCount", "0".into()),
        ]);
        data.extend(self.program());
        data.push(("ResourceAttributes", "-".into()));
        write(4656, is_let, data);
    }

    fn deleted(&self) {
        const NOTHING: &str = "{00000000-0000-0000-0000-000000000000}";
        let mut data = subject(self.client, self.process as u32);
        data.extend([("ObjectServer", "Security".into()), self.handle()]);
        data.extend(self.program());
        data.push(("TransactionId", NOTHING.into()));
        write(4660, true, data);
    }
}

type Control = unsafe extern "system" fn(u32, u64, u32, u64, u64, u64) -> Status;

/// Takes from the kernel what is done with the files, as long as the machine is on.
pub fn serve() {
    let Some(found) = function(c"ntdll.dll", c"NtSecurityControl") else {
        return;
    };
    // SAFETY: it is of that type.
    let call = unsafe { std::mem::transmute::<*const c_void, Control>(found) };
    let mut room = vec![0u8; size_of::<Request>() + MOST_DATA];
    loop {
        let mut needed = 0u64;
        let (at, size) = (room.as_mut_ptr() as u64, room.len() as u32);
        let needed_at = (&raw mut needed) as u64;
        // SAFETY: the size is that of the block, and the pointers are valid during the call.
        let status = unsafe { call(NEXT_NOTE, at, size, needed_at, 0, 0) };
        if status == Status::BUFFER_TOO_SMALL && needed as usize > room.len() {
            room.resize(needed as usize, 0);
            continue;
        }
        if status.is_failure() {
            return;
        }
        if let Some((request, data)) = Request::split(&room) {
            let data = data.get(..request.size as usize).unwrap_or_default();
            attend(&request, data);
        }
    }
}

fn attend(request: &Request, data: &[u8]) {
    let [process, rights, client] = request.values;
    let bits = policy()[place(audit::FILES)];
    if request.operation == kind::LOST {
        if bits != 0 {
            events::log(SECURITY, CLEARED, 1101, level::ERROR, &[]);
        }
        return;
    }
    let Some(end) = data.iter().position(|byte| *byte == 0) else {
        return;
    };
    let program = &String::from_utf8_lossy(&data[..end]);
    let data = &data[end + 1..];
    if request.operation == kind::KEY {
        // If it is not well written, there is nobody to tell.
        _ = key_used(client as u32, process, program, &mut Reader(data));
        return;
    }
    let path = &String::from_utf8_lossy(data);
    let one = Use {
        client: client as u32,
        process,
        program,
        what: "File",
        path,
        handle: request.handle,
        rights: rights as u32,
    };
    match request.operation {
        kind::USED if bits & SUCCESS != 0 => one.used(),
        kind::DELETED if bits & SUCCESS != 0 => one.deleted(),
        kind::DENIED if bits & FAILURE != 0 => one.denied(),
        _ => {}
    }
}

/// Which of those rights the list of a key asks to note.
fn noted_of(path: &str, who: &Who, rights: u32, is_let: bool) -> u32 {
    type Noted = unsafe extern "system" fn(*const u16, u32, *const u8, u32, u32, u32) -> u32;
    static FOUND: OnceLock<Option<Noted>> = OnceLock::new();
    let found = *FOUND.get_or_init(|| {
        let found = function(c"kernel32.dll", c"MiosNotedOfKey")?;
        // SAFETY: it is of that type.
        Some(unsafe { std::mem::transmute::<*const c_void, Noted>(found) })
    });
    let Some(noted) = found else { return 0 };
    let data = [&who.user[..], &who.groups].concat();
    let (at, size) = (data.as_ptr(), data.len() as u32);
    // SAFETY: the path ends in a null, and the size is that of the data.
    unsafe {
        noted(
            wide(path).as_ptr(),
            who.level,
            at,
            size,
            rights,
            is_let.into(),
        )
    }
}

fn kind_text(kind: u32) -> String {
    // `REG_NONE` is the first, and they go on as their numbers do.
    const FIRST: u32 = 1872;
    const LAST: u32 = 11;
    match kind {
        0..=LAST => format!("%%{}", FIRST + kind),
        _ => format!("{kind:#x}"),
    }
}

/// What a program says that it has done with a key.
fn key_used(client: u32, process: u64, program: &str, request: &mut Reader) -> Answer {
    let path = request.text()?;
    let (what, handle, rights) = (request.number()?, request.number()?, request.small()?);
    let is_let = match what {
        noted::USED | noted::CHANGED => true,
        noted::DENIED => false,
        _ => return Err(INVALID_PARAMETER),
    };
    let wanted = if is_let { SUCCESS } else { FAILURE };
    if policy()[place(audit::KEYS)] & wanted == 0 {
        return Ok(());
    }
    // It is not enough that it says so.
    let who = crate::native::who_of(process as u32, client).unwrap_or_else(|| Who::usual(client));
    let found = noted_of(&path, &who, rights, is_let);
    if found == 0 {
        return Ok(());
    }
    // Of what has been denied, everything that was asked for is said.
    let rights = if is_let { found } else { rights };
    let one = Use {
        client,
        process,
        program,
        what: "Key",
        path: &path,
        handle,
        rights,
    };
    match what {
        noted::USED => one.used(),
        noted::DENIED => one.denied(),
        _ => {
            const CREATED: &str = "%%1904";
            const MODIFIED: &str = "%%1905";
            const DELETED: &str = "%%1906";
            let name = request.text()?;
            let mut value = || {
                let (is_there, kind) = (request.number()? != 0, request.small()?);
                let text = request.text()?;
                Answer::Ok(is_there.then(|| (kind_text(kind), text)))
            };
            let (old, new) = (value()?, value()?);
            let done = match (&old, &new) {
                (None, _) => CREATED,
                (_, Some(_)) => MODIFIED,
                (_, None) => DELETED,
            };
            let nothing = || ("-".to_owned(), "-".to_owned());
            let (old, new) = (old.unwrap_or_else(nothing), new.unwrap_or_else(nothing));
            let mut data = subject(client, one.process as u32);
            data.extend([
                ("ObjectName", path.clone()),
                ("ObjectValueName", name),
                one.handle(),
                ("OperationType", done.into()),
                ("OldValueType", old.0),
                ("OldValue", old.1),
                ("NewValueType", new.0),
                ("NewValue", new.1),
            ]);
            data.extend(one.program());
            write(4657, true, data);
        }
    }
    Ok(())
}

/// What the services say about their own objects has less than what Windows writes: the rest is put
/// here, so that all of them have the same data.
pub fn complete(event: &mut Event, client: u32, process: u32, program: &str) {
    let is_bare = event.data.iter().all(|(name, _)| name.is_empty());
    let texts: Vec<String> = event.data.iter().map(|one| one.1.clone()).collect();
    let end = [
        ("ProcessId", format!("{process:#x}")),
        ("ProcessName", program.to_owned()),
    ];
    let mut data = subject(client, process);
    match (event.id, &texts[..]) {
        (4656, [server, what, name, handle, rights]) if is_bare => {
            data.extend([
                ("ObjectServer", server.clone()),
                ("ObjectType", what.clone()),
                ("ObjectName", name.clone()),
                ("HandleId", handle.clone()),
                ("TransactionId", "-".into()),
                ("AccessList", "-".into()),
                ("AccessReason", "-".into()),
                ("AccessMask", rights.clone()),
                ("PrivilegeList", "-".into()),
                ("RestrictedSidCount", "0".into()),
            ]);
            data.extend(end);
            data.push(("ResourceAttributes", "-".into()));
        }
        (4660, [server, handle]) if is_bare => {
            data.extend([
                ("ObjectServer", server.clone()),
                ("HandleId", handle.clone()),
            ]);
            data.extend(end);
            data.push(("TransactionId", "-".into()));
        }
        _ => return,
    }
    let data = data.into_iter().map(|(name, value)| (name.into(), value));
    event.data = data.collect();
}
