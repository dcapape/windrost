//! The part of `net` for the shared folders: `use`, `share` and `view`, and the password with which
//! the others come into this computer. They only use the functions that Windows has for it (`mpr`
//! and `netapi32`).

use crate::net::{done, more_help, pick, syntax, system_error, system_error_text, user_name};
use ordenes::accounts;
use ordenes::descriptor::{Descriptor, Entry};
use ordenes::line::wide;
use ordenes::registry::{self, Path, READ, WRITE};
use ordenes::{Failure, Result, confirm, read_line, say, secret};
use std::ptr::{null, null_mut};
use std::slice;

const NOT_SUPPORTED: u32 = 50;
const BAD_PASSWORD: u32 = 86;
const LOGON_FAILURE: u32 = 1326;
const DISK: u32 = 1;

/// `NETRESOURCEW`.
#[repr(C)]
struct Resource {
    scope: u32,
    kind: u32,
    display: u32,
    usage: u32,
    local: *const u16,
    remote: *const u16,
    comment: *const u16,
    provider: *const u16,
}

/// `USE_INFO_2`.
#[repr(C)]
struct UseInfo {
    local: *const u16,
    remote: *const u16,
    password: *const u16,
    status: u32,
    kind: u32,
    references: u32,
    uses: u32,
    user: *const u16,
    domain: *const u16,
}

/// `SHARE_INFO_502`; `SHARE_INFO_1` is its first three.
#[repr(C)]
struct ShareInfo {
    name: *const u16,
    kind: u32,
    comment: *const u16,
    permissions: u32,
    most: u32,
    current: u32,
    path: *const u16,
    password: *const u16,
    reserved: u32,
    security: *const u8,
}

#[repr(C)]
struct ShortShareInfo {
    name: *const u16,
    kind: u32,
    comment: *const u16,
}

#[link(name = "mpr", kind = "raw-dylib")]
unsafe extern "system" {
    fn WNetUseConnectionW(
        window: usize,
        resource: *const Resource,
        password: *const u16,
        user: *const u16,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
        result: *mut u32,
    ) -> u32;
    fn WNetCancelConnection2W(name: *const u16, flags: u32, force: i32) -> u32;
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetUseEnum(
        server: *const u16,
        level: u32,
        target: *mut *mut UseInfo,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u32,
    ) -> u32;
    fn NetShareEnum(
        server: *const u16,
        level: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u32,
    ) -> u32;
    fn NetShareAdd(server: *const u16, level: u32, one: *const u8, wrong: *mut u32) -> u32;
    fn NetShareSetInfo(
        server: *const u16,
        name: *const u16,
        level: u32,
        one: *const u8,
        wrong: *mut u32,
    ) -> u32;
    fn NetShareDel(server: *const u16, name: *const u16, reserved: u32) -> u32;
    fn NetUserSetInfo(
        server: *const u16,
        name: *const u16,
        level: u32,
        one: *const u8,
        wrong: *mut u32,
    ) -> u32;
    fn NetServerEnum(
        server: *const u16,
        level: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        kinds: u32,
        domain: *const u16,
        resume: *mut u32,
    ) -> u32;
    fn NetApiBufferFree(block: *mut u8) -> u32;
}

const ALL: u32 = u32::MAX;

unsafe fn text(from: *const u16) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *from.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(from, length))
    }
}

fn check(error: u32) -> Result {
    match error {
        0 => Ok(()),
        error => Err(system_error(error)),
    }
}

fn is(argument: &str, name: &str) -> bool {
    argument.eq_ignore_ascii_case(name)
}

/// What follows the name of an option, as in `/user:me`.
fn value<'a>(argument: &'a str, name: &str) -> Option<&'a str> {
    let start = argument.get(..name.len())?;
    start
        .eq_ignore_ascii_case(name)
        .then(|| &argument[name.len()..])
}

fn line() {
    say!("{}", "-".repeat(79));
}

// --- net use ---

struct Use {
    local: String,
    remote: String,
    user: String,
    is_there: bool,
    kind: u32,
    times: u32,
}

fn uses() -> Result<Vec<Use>> {
    let (mut target, mut read, mut total) = (null_mut(), 0, 0);
    // SAFETY: the pointers are valid during the call, and what it gives is freed here.
    unsafe {
        check(NetUseEnum(
            null(),
            2,
            &mut target,
            ALL,
            &mut read,
            &mut total,
            null_mut(),
        ))?;
        let all = (0..read as usize).map(|at| {
            let one = &*target.add(at);
            let (domain, user) = (text(one.domain), text(one.user));
            Use {
                local: text(one.local),
                remote: text(one.remote),
                user: match domain.is_empty() {
                    true => user,
                    false => format!(r"{domain}\{user}"),
                },
                is_there: one.status == 0,
                kind: one.kind,
                times: one.uses,
            }
        });
        let all = all.collect();
        NetApiBufferFree(target.cast());
        Ok(all)
    }
}

const SETTINGS: &str =
    r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Network\Persistent Connections";
const REMEMBERS: &str = "SaveConnections";

/// Whether the drives are there again the next time, unless something else is said.
fn remembers() -> bool {
    let key = Path::parse(SETTINGS).and_then(|path| path.open(READ).ok());
    let value = key.and_then(|key| key.value(REMEMBERS).ok());
    let text = value.map(|value| registry::until_null(&registry::units(&value.data)));
    !text.is_some_and(|text| is(&text, "no"))
}

fn set_remembers(value: bool) -> Result {
    let path = Path::parse(SETTINGS).ok_or_else(|| system_error(NOT_SUPPORTED))?;
    let data = registry::text_data(if value { "yes" } else { "no" });
    let done = path
        .create(READ | WRITE)
        .and_then(|(key, _)| key.set(REMEMBERS, registry::SZ, &data));
    done.map_err(system_error)
}

fn say_remembers(value: bool) {
    match value {
        true => say!("New connections will be remembered.\r\n"),
        false => say!("New connections will not be remembered.\r\n"),
    }
}

fn list_uses() -> Result<u8> {
    let all = uses()?;
    say_remembers(remembers());
    if all.is_empty() {
        say!("There are no entries in the list.\r\n");
        return Ok(0);
    }
    say!("\r\nStatus       Local     Remote                    Network\r\n");
    line();
    for one in all {
        let state = if one.is_there { "OK" } else { "Disconnected" };
        let provider = "Microsoft Windows Network";
        match one.remote.chars().count() > 25 {
            true => {
                say!("{state:12} {:9} {}", one.local, one.remote);
                say!("{:48} {provider}", "");
            }
            false => say!("{state:12} {:9} {:25} {provider}", one.local, one.remote),
        }
    }
    done()
}

fn show_use(name: &str) -> Result<u8> {
    const NOT_CONNECTED: u32 = 2250;
    let is_it = |one: &Use| is(&one.local, name) || is(&one.remote, name);
    let one = uses()?.into_iter().find(is_it);
    let one = one.ok_or_else(|| system_error(NOT_CONNECTED))?;
    say!("Local name        {}", one.local);
    say!("Remote name       {}", one.remote);
    say!(
        "Resource type     {}",
        if one.kind == 0 { "Disk" } else { "IPC" }
    );
    say!(
        "Status            {}",
        if one.is_there { "OK" } else { "Disconnected" }
    );
    say!("# Opens           0");
    say!("# Connections     {}", one.times);
    if !one.user.is_empty() {
        say!("User name         {}", one.user);
    }
    done()
}

/// `CONNECT_UPDATE_PROFILE`, `CONNECT_REDIRECT` and `CONNECT_CMD_SAVECRED`.
const UPDATE_PROFILE: u32 = 1;
const REDIRECT: u32 = 0x80;
const SAVE_PASSWORD: u32 = 0x1000;

struct Wanted {
    local: String,
    remote: String,
    user: Option<String>,
    password: Option<String>,
    flags: u32,
}

impl Wanted {
    /// Gives the letter that it has.
    fn connect(&self) -> std::result::Result<String, u32> {
        let optional = |text: &Option<String>| text.as_deref().map(wide);
        let (user, password) = (optional(&self.user), optional(&self.password));
        let pointer = |text: &Option<Vec<u16>>| text.as_ref().map_or(null(), |text| text.as_ptr());
        let (local, remote) = (wide(&self.local), wide(&self.remote));
        let resource = Resource {
            scope: 0,
            kind: DISK,
            display: 0,
            usage: 0,
            local: if self.local.is_empty() {
                null()
            } else {
                local.as_ptr()
            },
            remote: remote.as_ptr(),
            comment: null(),
            provider: null(),
        };
        let mut name = [0; 1024];
        let (mut size, mut result) = (name.len() as u32, 0);
        // SAFETY: the texts end in a null, and the size is that of the name.
        unsafe {
            let error = WNetUseConnectionW(
                0,
                &resource,
                pointer(&password),
                pointer(&user),
                self.flags,
                name.as_mut_ptr(),
                &mut size,
                &mut result,
            );
            match error {
                0 => Ok(text(name.as_ptr())),
                error => Err(error),
            }
        }
    }

    fn server(&self) -> &str {
        let rest = self.remote.trim_start_matches('\\');
        rest.split('\\').next().unwrap_or(rest)
    }
}

/// Without a console, the password comes in as any other line.
fn ask_password(question: &str) -> Result<String> {
    match secret::ask(question)? {
        Some(password) => Ok(password),
        None => Ok(read_line().unwrap_or_default()),
    }
}

fn delete_uses(name: &str, is_sure: bool) -> Result<u8> {
    const OPEN_FILES: u32 = 2401;
    let names: Vec<String> = match name {
        "*" => {
            let all = uses()?.into_iter();
            let name = |one: Use| {
                if one.local.is_empty() {
                    one.remote
                } else {
                    one.local
                }
            };
            all.map(name).collect()
        }
        name => vec![name.to_owned()],
    };
    if name == "*" {
        if names.is_empty() {
            say!("There are no entries in the list.\r\n");
            return Ok(0);
        }
        say!("You have these remote connections:\r\n");
        names.iter().for_each(|name| say!("    {name}"));
        say!("Continuing will cancel the connections.\r\n");
        if !is_sure && !confirm("Do you want to continue this operation? (Y/N) [N]: ") {
            return Ok(2);
        }
    }
    for name in &names {
        let wide_name = wide(name);
        // SAFETY: the name ends in a null.
        let cancel =
            |force| unsafe { WNetCancelConnection2W(wide_name.as_ptr(), UPDATE_PROFILE, force) };
        let mut error = cancel(is_sure.into());
        if error == OPEN_FILES {
            say!("There are open files and/or incomplete directory searches pending on the");
            say!("connection to {name}.\r\n");
            if !confirm("Is it OK to continue disconnecting and force them closed? (Y/N) [N]: ") {
                return Ok(2);
            }
            error = cancel(1);
        }
        check(error)?;
    }
    match name {
        "*" => done(),
        name => {
            say!("{name} was deleted successfully.\r\n");
            Ok(0)
        }
    }
}

pub fn using(arguments: &[String]) -> Result<u8> {
    let mut words = Vec::new();
    let (mut user, mut saves, mut deletes, mut is_sure) = (None, false, false, false);
    let mut persistent = None;
    for argument in arguments {
        if !argument.starts_with('/') {
            words.push(argument.as_str());
        } else if let Some(name) = value(argument, "/user:").or(value(argument, "/u:")) {
            user = Some(name.to_owned());
        } else if let Some(answer) = value(argument, "/persistent:").or(value(argument, "/p:")) {
            persistent = Some(match answer.to_lowercase().as_str() {
                "yes" | "y" => true,
                "no" | "n" => false,
                _ => return Err(syntax("USE")),
            });
        } else if is(argument, "/savecred") {
            saves = true;
        } else if is(argument, "/delete") || is(argument, "/d") {
            deletes = true;
        } else if is(argument, "/y") {
            is_sure = true;
        } else if is(argument, "/global") {
            // They are always for everybody.
        } else if [
            "/home",
            "/smartcard",
            "/requireintegrity",
            "/requireprivacy",
        ]
        .iter()
        .any(|one| is(argument, one))
            || value(argument, "/transport:").is_some()
        {
            // Better than connecting without what has been asked for.
            return Err(system_error(NOT_SUPPORTED));
        } else {
            return Err(syntax("USE"));
        }
    }
    if let (Some(value), true) = (persistent, words.is_empty()) {
        set_remembers(value)?;
        say_remembers(value);
        return done();
    }
    let (first, rest) = match words.split_first() {
        None if arguments.is_empty() => return list_uses(),
        None => return Err(syntax("USE")),
        Some((first, rest)) => (*first, rest),
    };
    if deletes {
        return match rest {
            // `net use z: \\computer\folder /delete` is also right.
            [] | [_] => delete_uses(first, is_sure),
            _ => Err(syntax("USE")),
        };
    }
    let (local, remote, password) = match (first.starts_with(r"\\"), rest) {
        (true, []) => ("", first, None),
        (true, [password]) => ("", first, Some(*password)),
        (false, []) if user.is_none() => return show_use(first),
        (false, [remote]) => (first, *remote, None),
        (false, [remote, password]) => (first, *remote, Some(*password)),
        _ => return Err(syntax("USE")),
    };
    let mut wanted = Wanted {
        local: if local == "*" {
            String::new()
        } else {
            local.trim_end_matches('\\').into()
        },
        remote: remote.trim_end_matches('\\').into(),
        user,
        password: password
            .filter(|&password| password != "*")
            .map(str::to_owned),
        flags: if saves { SAVE_PASSWORD } else { 0 },
    };
    if local == "*" {
        wanted.flags |= REDIRECT;
    }
    if !local.is_empty() && persistent.unwrap_or_else(remembers) {
        wanted.flags |= UPDATE_PROFILE;
    }
    if password == Some("*") || saves && wanted.password.is_none() {
        if saves && wanted.user.is_none() {
            let question = format!("Enter the user name for '{}': ", wanted.server());
            wanted.user = Some(ask(&question));
        }
        let question = format!("Type the password for {}: ", wanted.remote);
        wanted.password = Some(ask_password(&question)?);
    }
    let mut result = wanted.connect();
    if let Err(LOGON_FAILURE | BAD_PASSWORD) = result
        && wanted.password.is_none()
    {
        say!("The password is invalid for {}.\r\n", wanted.remote);
        let server = wanted.server().to_owned();
        if wanted.user.is_none() {
            wanted.user = Some(ask(&format!("Enter the user name for '{server}': ")));
        }
        let user = wanted.user.as_deref().unwrap_or_default();
        if !user.is_empty() {
            let question = format!("Enter the password for '{user}' to connect to '{server}': ");
            wanted.password = Some(ask_password(&question)?);
            result = wanted.connect();
        }
    }
    let name = result.map_err(system_error)?;
    if local == "*" {
        say!("Drive {name} is now connected to {}.\r\n", wanted.remote);
    }
    done()
}

fn ask(question: &str) -> String {
    ordenes::print(format_args!("{question}"));
    read_line().unwrap_or_default().trim().to_owned()
}

// --- net share ---

struct Share {
    name: String,
    kind: u32,
    comment: String,
    path: String,
    security: Vec<u8>,
}

const PIPES: u32 = 3;

unsafe fn share_enum<T>(
    server: *const u16,
    level: u32,
    read: impl Fn(&T) -> Share,
) -> Result<Vec<Share>> {
    let (mut target, mut count, mut total) = (null_mut(), 0, 0);
    // SAFETY: the pointers are valid during the call, what it gives is freed here, and the caller
    // guarantees that `T` is that of the level.
    unsafe {
        let error = NetShareEnum(
            server,
            level,
            &mut target,
            ALL,
            &mut count,
            &mut total,
            null_mut(),
        );
        check(error)?;
        let all = (0..count as usize).map(|at| read(&*target.cast::<T>().add(at)));
        let all = all.collect();
        NetApiBufferFree(target);
        Ok(all)
    }
}

fn own_shares() -> Result<Vec<Share>> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetSecurityDescriptorLength(descriptor: *const u8) -> u32;
    }
    // SAFETY: it is the structure of that level, and its pointers are valid while it is read.
    unsafe {
        share_enum(null(), 502, |one: &ShareInfo| Share {
            name: text(one.name),
            kind: one.kind,
            comment: text(one.comment),
            path: text(one.path),
            security: match one.security.is_null() {
                true => Vec::new(),
                false => {
                    let size = GetSecurityDescriptorLength(one.security) as usize;
                    slice::from_raw_parts(one.security, size).to_vec()
                }
            },
        })
    }
}

fn shares_of(server: &str) -> Result<Vec<Share>> {
    let server = wide(server);
    // SAFETY: the same.
    unsafe {
        share_enum(server.as_ptr(), 1, |one: &ShortShareInfo| Share {
            name: text(one.name),
            kind: one.kind,
            comment: text(one.comment),
            path: String::new(),
            security: Vec::new(),
        })
    }
}

/// The rights with which each word stands, as Windows gives them.
const RIGHTS: [(&str, u32); 3] = [
    ("READ", 0x12_00A9),
    ("CHANGE", 0x13_01BF),
    ("FULL", 0x1F_01FF),
];

/// `Everyone, READ`.
fn permissions(security: &[u8]) -> Vec<String> {
    let Some(entries) = Descriptor::parse(security).and_then(|own| own.list) else {
        return vec!["Everyone, FULL".into()];
    };
    let entries = entries.iter().map(|entry| {
        let known = RIGHTS.iter().find(|right| right.1 == entry.rights);
        let rights = known.map_or_else(|| format!("{:#x}", entry.rights), |right| right.0.into());
        let rights = match entry.kind == comun::access::ALLOW {
            true => rights,
            false => format!("DENY {rights}"),
        };
        format!("{}, {rights}", accounts::name_of(&entry.who))
    });
    entries.collect()
}

/// `user,right`, as they come after `/grant:`. Together they take the place of those that there
/// were.
fn read_grants(all: &[String]) -> Result<Vec<u8>> {
    let mut entries = Vec::new();
    for one in all {
        let (name, right) = one.rsplit_once(',').ok_or_else(|| syntax("SHARE"))?;
        let right = RIGHTS.iter().find(|known| is(known.0, right.trim()));
        let who = accounts::account(name.trim());
        entries.push(Entry {
            kind: comun::access::ALLOW,
            flags: 0,
            rights: right.ok_or_else(|| syntax("SHARE"))?.1,
            who: who.ok_or_else(|| system_error(1332))?,
        });
    }
    let whole = Descriptor {
        list: Some(entries),
        ..Descriptor::default()
    };
    Ok(whole.bytes(0))
}

fn list_shares() -> Result<u8> {
    let all = own_shares()?;
    say!("\r\nShare name   Resource                        Remark\r\n");
    line();
    for one in all {
        match one.name.chars().count() > 12 {
            true => {
                say!("{}", one.name);
                say!("{:12} {:31} {}", "", one.path, one.comment);
            }
            false => say!("{:12} {:31} {}", one.name, one.path, one.comment),
        }
    }
    done()
}

fn no_share() -> Failure {
    more_help("This shared resource does not exist.", 2310)
}

fn show_share(name: &str) -> Result<u8> {
    let one = own_shares()?.into_iter().find(|one| is(&one.name, name));
    let one = one.ok_or_else(no_share)?;
    say!("Share name        {}", one.name);
    say!("Path              {}", one.path);
    say!("Remark            {}", one.comment);
    say!("Maximum users     No limit");
    say!("Users             ");
    say!("Caching           Manual caching of documents");
    for (at, one) in permissions(&one.security).iter().enumerate() {
        say!("{:17} {one}", if at == 0 { "Permission" } else { "" });
    }
    say!("");
    done()
}

fn delete_share(name: &str) -> Result<u8> {
    // By its name or by its folder, which can have several.
    let all = own_shares()?.into_iter();
    let folder = name.trim_end_matches('\\');
    let is_it = |one: &Share| is(&one.name, name) || is(one.path.trim_end_matches('\\'), folder);
    let names: Vec<String> = all.filter(is_it).map(|one| one.name).collect();
    if names.is_empty() {
        return Err(no_share());
    }
    for name in names {
        let wide = wide(&name);
        // SAFETY: the name ends in a null.
        check(unsafe { NetShareDel(null(), wide.as_ptr(), 0) })?;
        say!("{name} was deleted successfully.\r\n");
    }
    Ok(0)
}

pub fn share(arguments: &[String]) -> Result<u8> {
    let mut words = Vec::new();
    let (mut comment, mut grants, mut deletes) = (None, Vec::new(), false);
    let mut changes = false;
    for argument in arguments {
        if !argument.starts_with('/') {
            words.push(argument.as_str());
        } else if let Some(text) = value(argument, "/remark:") {
            comment = Some(text.trim_matches('"').to_owned());
        } else if let Some(grant) = value(argument, "/grant:") {
            grants.push(grant.to_owned());
        } else if is(argument, "/delete") || is(argument, "/d") {
            deletes = true;
        } else if is(argument, "/unlimited") || is(argument, "/cache:manual") {
            changes = true;
        } else if value(argument, "/users:").is_some() || value(argument, "/cache:").is_some() {
            // It would not be enforced.
            return Err(system_error(NOT_SUPPORTED));
        } else if !is(argument, "/y") {
            return Err(syntax("SHARE"));
        }
    }
    let [word] = words[..] else {
        return match words.is_empty() && arguments.is_empty() {
            true => list_shares(),
            false => Err(syntax("SHARE")),
        };
    };
    if deletes {
        return delete_share(word);
    }
    let security = match grants.is_empty() {
        true => Vec::new(),
        false => read_grants(&grants)?,
    };
    let pointer = match security.is_empty() {
        true => null(),
        false => security.as_ptr(),
    };
    // `name=folder`: a letter and a colon are of a folder.
    if let Some((name, path)) = word.split_once('=') {
        let (wide_name, path) = (wide(name), wide(path.trim_matches('"')));
        let comment = wide(&comment.unwrap_or_default());
        let one = ShareInfo {
            name: wide_name.as_ptr(),
            kind: 0,
            comment: comment.as_ptr(),
            permissions: 0,
            most: u32::MAX,
            current: 0,
            path: path.as_ptr(),
            password: null(),
            reserved: 0,
            security: pointer,
        };
        // SAFETY: the structure is that of the level, and its texts end in a null.
        check(unsafe { NetShareAdd(null(), 502, (&raw const one).cast(), null_mut()) })?;
        say!("{name} was shared successfully.\r\n");
        if !crate::net::has_password()? {
            say!(
                "Nobody can use it from another computer until {} has a password:",
                user_name()
            );
            say!("NET USER {} *\r\n", user_name());
        }
        return Ok(0);
    }
    if comment.is_none() && security.is_empty() && !changes {
        return show_share(word);
    }
    let name = wide(word);
    if let Some(comment) = comment {
        let comment = wide(&comment);
        let one = comment.as_ptr();
        // SAFETY: `SHARE_INFO_1004` is a pointer to a text.
        check(unsafe {
            NetShareSetInfo(
                null(),
                name.as_ptr(),
                1004,
                (&raw const one).cast(),
                null_mut(),
            )
        })?;
    }
    if !security.is_empty() {
        let one = (0_u64, pointer);
        let one = [one.0, one.1 as u64];
        // SAFETY: `SHARE_INFO_1501` is a number and a descriptor.
        check(unsafe {
            NetShareSetInfo(null(), name.as_ptr(), 1501, one.as_ptr().cast(), null_mut())
        })?;
    }
    done()
}

// --- net view ---

pub fn view(arguments: &[String]) -> Result<u8> {
    let (options, words): (Vec<&String>, Vec<&String>) =
        arguments.iter().partition(|one| one.starts_with('/'));
    if options.iter().any(|one| !is(one, "/all")) {
        return Err(syntax("VIEW"));
    }
    let server = match words[..] {
        [] => {
            let (mut target, mut read, mut total) = (null_mut(), 0, 0);
            // SAFETY: the pointers are valid during the call.
            let error = unsafe {
                let (all, none) = (ALL, null());
                NetServerEnum(
                    none,
                    101,
                    &mut target,
                    all,
                    &mut read,
                    &mut total,
                    all,
                    none,
                    null_mut(),
                )
            };
            // Not even Windows knows it without the first version of SMB.
            return Err(system_error(error));
        }
        [server] if server.starts_with(r"\\") => server.trim_end_matches('\\'),
        _ => return Err(syntax("VIEW")),
    };
    let mut all = shares_of(server)?;
    if options.is_empty() {
        all.retain(|one| !one.name.ends_with('$'));
    }
    say!("Shared resources at {server}\r\n\r\n\r\n");
    if all.is_empty() {
        say!("There are no entries in the list.\r\n");
        return Ok(0);
    }
    let uses = uses().unwrap_or_default();
    let width = all.iter().map(|one| one.name.chars().count()).max();
    let width = width.unwrap_or(0).max("Share name".len());
    say!("{:width$}  Type  Used as  Comment\r\n", "Share name");
    line();
    for one in all {
        let kind = match one.kind & 0xFFFF {
            0 => "Disk",
            1 => "Print",
            PIPES => "IPC",
            _ => "",
        };
        let remote = format!(r"{server}\{}", one.name);
        let known = uses.iter().find(|one| is(&one.remote, &remote));
        let local = known.map_or("", |known| &known.local);
        let text = format!("{:width$}  {kind:5} {local:8} {}", one.name, one.comment);
        say!("{}", text.trim_end());
    }
    done()
}

// --- net user ---

/// Only from other computers: in this one it is never asked for.
pub fn set_password(user: &str, given: &str) -> Result<u8> {
    let password = match given {
        "*" => {
            let first = ask_password("Type a password for the user: ")?;
            let second = ask_password("Retype the password to confirm: ")?;
            if first != second {
                return Err(system_error_text(
                    BAD_PASSWORD,
                    "The passwords do not match.",
                ));
            }
            first
        }
        given => given.to_owned(),
    };
    let (user, password) = (wide(user), wide(&password));
    let one = password.as_ptr();
    // SAFETY: `USER_INFO_1003` is a pointer to a text.
    check(unsafe {
        NetUserSetInfo(
            null(),
            user.as_ptr(),
            1003,
            (&raw const one).cast(),
            null_mut(),
        )
    })?;
    done()
}

/// What is said of the errors of the network, in the words of Windows.
pub fn words(error: u32) -> Option<&'static str> {
    pick(
        &[
            (53, "The network path was not found."),
            (64, "The specified network name is no longer available."),
            (65, "Network access is denied."),
            (66, "The network resource type is not correct."),
            (67, "The network name cannot be found."),
            (85, "The local device name is already in use."),
            (86, "The specified network password is not correct."),
            (1200, "The specified device name is invalid."),
            (
                1203,
                "The network path was either typed incorrectly, does not exist, or the network \
            provider is not currently available.",
            ),
            (
                1219,
                "Multiple connections to a server or shared resource by the same user, using more \
            than one user name, are not allowed. Disconnect all previous connections to the server \
            or shared resource and try again.",
            ),
            (1222, "The network is not present or not started."),
            (1248, "No more local devices are available."),
            (1326, "The user name or password is incorrect."),
            (
                1327,
                "Account restrictions are preventing this user from signing in.",
            ),
            (
                1332,
                "No mapping between account names and security IDs was done.",
            ),
            (2114, "The Server service is not started."),
            (2116, "The device or directory does not exist."),
            (2118, "The name has already been shared."),
            (2221, "The user name could not be found."),
            (2250, "The network connection could not be found."),
            (2310, "This shared resource does not exist."),
            (
                2401,
                "This network connection has files open or requests pending.",
            ),
            (
                6118,
                "The list of servers for this workgroup is not currently available",
            ),
        ],
        error,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_with_a_value() {
        assert_eq!(value("/USER:me", "/user:"), Some("me"));
        assert_eq!(value("/user", "/user:"), None);
        assert_eq!(value("/ñ", "/remark:"), None);
    }

    #[test]
    fn permissions_of_a_folder() {
        let usual = ordenes::descriptor::from_text("D:(A;;0x1200a9;;;WD)")
            .ok()
            .unwrap();
        let shown = permissions(&usual);
        assert_eq!(shown.len(), 1);
        assert!(shown[0].ends_with(", READ"), "{shown:?}");
    }
}
