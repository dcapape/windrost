//! The accounts of this computer: who each one is, signing in as another one, and the functions of
//! `netapi32` that list and change them. `lsass.exe` does the work.

use crate::net_folders::{Table, code, field, give_all, optional_text, text_field};
use crate::other::copy_sized;
use crate::process::{self, ProcessInformation, StartupInfo};
use crate::security::{IS_ALIAS, IS_USER, Who, who, who_of};
use crate::services::is_this;
use crate::system::COMPUTER;
use crate::text::{to_wide, wide};
use crate::{Bool, FALSE, TRUE, environment, error, fail, service};
use accounts::{
    Group, Listed, Parts, Reader, Rules, User, error as wrong, flag, id_of, operation, sid_of,
};
use alloc::string::String;
use alloc::vec::Vec;
use comun::keeper;
use comun::user::Lock;

type Result<T = ()> = core::result::Result<T, u32>;

const INVALID_LEVEL: u32 = 124;

/// What `lsass.exe` answers.
pub fn ask(what: u64, parts: Parts) -> Result<Vec<u8>> {
    let request = [Parts::default().number(what).0, parts.0].concat();
    service::ask(keeper::ACCOUNTS, service::Parts(request))
}

/// The last list, and when it was asked for.
static LAST: Lock<Option<(u64, Listed)>> = Lock::new(None);

fn change(what: u64, parts: Parts) -> Result {
    let answer = ask(what, parts).map(drop);
    *LAST.lock() = None;
    answer
}

/// All of them. Whoever asks about many names one after another gets the same one for a moment.
pub fn listed() -> Result<Listed> {
    const MOMENT_MS: u64 = 1000;
    let now = crate::time::GetTickCount64();
    if let Some((when, all)) = &*LAST.lock()
        && now.wrapping_sub(*when) < MOMENT_MS
    {
        return Ok(all.clone());
    }
    let all = Listed::take(&mut Reader(&ask(operation::LIST, Parts::default())?))?;
    *LAST.lock() = Some((now, all.clone()));
    Ok(all)
}

/// The same for names. A confined program cannot ask, and it only knows the usual ones.
fn known() -> Listed {
    listed().unwrap_or_else(|_| Listed::usual())
}

/// Looks for something in the list. If it is not in the one of a moment ago, another program may have
/// just created it.
fn search<T>(find: impl Fn(&Listed) -> Option<T>) -> Option<T> {
    let when = || LAST.lock().as_ref().map(|last| last.0);
    let before = when();
    let found = find(&known());
    if found.is_some() || before.is_none() || before != when() {
        return found;
    }
    *LAST.lock() = None;
    find(&known())
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

// --- Who each one is ---

/// The name of whoever this thread acts for.
pub fn own_name() -> String {
    /// It is asked for all the time, and it does not change while the program is open.
    static OWN: Lock<Option<(Vec<u8>, String)>> = Lock::new(None);
    let sid = who().user;
    if let Some((known, name)) = &*OWN.lock()
        && *known == sid
    {
        return name.clone();
    }
    let all = known();
    let found = all.users.iter().find(|user| user.sid() == sid);
    let Some(user) = found else {
        return text(&environment::find(&units("USERNAME")).unwrap_or_default());
    };
    *OWN.lock() = Some((sid, user.name.clone()));
    user.name.clone()
}

/// The name of an identifier of this computer, its domain and its kind.
pub fn name_of(sid: &[u8]) -> Option<(String, &'static str, u32)> {
    id_of(sid)?;
    search(|all| {
        if let Some(user) = all.users.iter().find(|user| user.sid() == sid) {
            return Some((user.name.clone(), COMPUTER, IS_USER));
        }
        let group = all.groups.iter().find(|group| group.sid == sid)?;
        Some((group.name.clone(), COMPUTER, IS_ALIAS))
    })
}

/// The other way round.
pub fn sid_by_name(name: &str) -> Option<(Vec<u8>, &'static str, u32)> {
    search(|all| {
        if let Some(user) = all.user(name) {
            return Some((user.sid(), COMPUTER, IS_USER));
        }
        let group = all
            .group(name)
            .filter(|group| id_of(&group.sid).is_some())?;
        Some((group.sid.clone(), COMPUTER, IS_ALIAS))
    })
}

/// The folder of a user, if it has one already.
fn profile_of(user: &[u8]) -> Option<String> {
    let all = known();
    let user = all.users.into_iter().find(|one| one.sid() == user)?;
    (!user.profile.is_empty()).then_some(user.profile)
}

/// That of whoever this thread acts for.
pub fn own_profile() -> String {
    let given = || text(&environment::find(&units("USERPROFILE")).unwrap_or_default());
    profile_of(&who().user).unwrap_or_else(given)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameW(buffer: *mut u16, size: *mut u32) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { copy_sized(&units(&own_name()), buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameA(buffer: *mut u8, size: *mut u32) -> Bool {
    let name = crate::services::to_ansi(&units(&own_name()));
    // SAFETY: the caller guarantees it.
    unsafe { copy_sized(&name, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserProfileDirectoryW(
    token: u64,
    buffer: *mut u16,
    size: *mut u32,
) -> Bool {
    let Some(of) = who_of(token) else {
        return FALSE;
    };
    let path = match profile_of(&of.user) {
        Some(path) => path,
        None if of.user == who().user => own_profile(),
        None => return fail(error::FILE_NOT_FOUND),
    };
    // SAFETY: the caller guarantees it.
    unsafe { copy_sized(&units(&path), buffer, size) }
}

/// The variables of another user: those of this one with its name and its folder.
pub fn variables_of(of: &Who, block: Vec<u16>) -> Vec<u16> {
    let all = known();
    let Some(user) = all.users.iter().find(|user| user.sid() == of.user) else {
        return block;
    };
    if of.user == who().user || user.profile.is_empty() {
        return block;
    }
    let texts = block.split(|&unit| unit == 0);
    let texts = texts.take_while(|text| !text.is_empty()).map(text);
    let pairs = texts.filter_map(|one| {
        // Those of the folders of each drive start with an equals sign, and are of whoever has them.
        let (name, value) = one.split_once('=').filter(|(name, _)| !name.is_empty())?;
        Some((name.into(), value.into()))
    });
    accounts::environment(pairs.collect(), &own_profile(), user, COMPUTER)
}

// --- Signing in ---

/// `COMPUTER\name`, `.\name` or a name and a domain. Of others nothing is known.
fn name_in(name: &[u16], domain: &[u16]) -> Result<String> {
    let name = text(name);
    let (domain, name) = match name.split_once('\\') {
        Some((domain, name)) => (units(domain), name.into()),
        None => (domain.to_vec(), name),
    };
    match is_this(&domain) {
        true => Ok(name),
        false => Err(wrong::LOGON_FAILURE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogonUserW(
    name: *const u16,
    domain: *const u16,
    password: *const u16,
    kind: u32,
    _provider: u32,
    target: *mut u64,
) -> Bool {
    if name.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let (name, domain, password) =
        unsafe { (wide(name), optional_text(domain), optional_text(password)) };
    let signed = name_in(name, domain).and_then(|name| {
        let request = Parts::default().text(&name).text(&text(password));
        let answer = ask(operation::SIGN_IN, request.number(kind))?;
        Reader(&answer).number()
    });
    match signed {
        Ok(token) => {
            // SAFETY: the caller guarantees it.
            unsafe { *target = token };
            TRUE
        }
        Err(error) => {
            // SAFETY: the same.
            unsafe { *target = 0 };
            fail(error)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogonUserA(
    name: *const u8,
    domain: *const u8,
    password: *const u8,
    kind: u32,
    provider: u32,
    target: *mut u64,
) -> Bool {
    // SAFETY: the caller guarantees it, and the texts last until the end.
    unsafe {
        let [name, domain, password] = [name, domain, password].map(|one| match one.is_null() {
            true => alloc::vec![0],
            false => to_wide(one),
        });
        let (name, domain, password) = (name.as_ptr(), domain.as_ptr(), password.as_ptr());
        LogonUserW(name, domain, password, kind, provider, target)
    }
}

/// Ours, for `secur32.dll`: a whole request for `lsass.exe`, which looks itself at who asks. The
/// answer is released with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosAskAccounts(
    request: *const u8,
    size: usize,
    target: *mut *mut u8,
    given: *mut usize,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let request = unsafe { core::slice::from_raw_parts(request, size) }.to_vec();
    match service::ask(keeper::ACCOUNTS, service::Parts(request)) {
        Ok(answer) => {
            let block = crate::memory::LocalAlloc(0, answer.len().max(1));
            if block.is_null() {
                return error::NOT_ENOUGH_MEMORY;
            }
            // SAFETY: the block is that large, and the caller guarantees the other pointers.
            unsafe {
                block.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
                (*target, *given) = (block, answer.len());
            }
            0
        }
        Err(code) => code,
    }
}

/// Ours, for `sspi_rs.dll`: whoever comes in over the network with NTLM, whose password nobody sends.
/// Gives its credentials and the key of the conversation.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosNetworkSignIn(
    name: *const u16,
    domain: *const u16,
    challenge: *const [u8; 8],
    response: *const u8,
    size: usize,
    package: *const u16,
    token: *mut u64,
    key: *mut [u8; 16],
) -> u32 {
    // SAFETY: the caller guarantees it.
    let request = unsafe {
        let [name, domain, package] = [name, domain, package].map(|one| text(optional_text(one)));
        let parts = Parts::default().text(&name).text(&domain).put(&*challenge);
        parts
            .put(core::slice::from_raw_parts(response, size))
            .text(&package)
    };
    let signed = ask(operation::NETWORK_SIGN_IN, request).and_then(|answer| {
        let mut answer = Reader(&answer);
        let given = answer.number()?;
        let new = answer.take()?.try_into();
        // SAFETY: the caller guarantees it.
        unsafe {
            *token = given;
            *key = new.map_err(|_| error::INVALID_PARAMETER)?;
        }
        Ok(())
    });
    signed.err().unwrap_or(0)
}

/// The same, and it says who it is. The rest is of domains.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogonUserExW(
    name: *const u16,
    domain: *const u16,
    password: *const u16,
    kind: u32,
    provider: u32,
    target: *mut u64,
    sid: *mut *mut u8,
    profile: *mut *mut u8,
    profile_size: *mut u32,
    _quotas: *mut u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !profile.is_null() {
            *profile = core::ptr::null_mut();
        }
        if !profile_size.is_null() {
            *profile_size = 0;
        }
        if LogonUserW(name, domain, password, kind, provider, target) == FALSE {
            return FALSE;
        }
        if !sid.is_null() {
            let user = who_of(*target).map(|who| who.user).unwrap_or_default();
            *sid = crate::memory::LocalAlloc(0, user.len().max(1));
            if (*sid).is_null() {
                crate::file::CloseHandle(*target);
                return fail(error::NOT_ENOUGH_MEMORY);
            }
            (*sid).copy_from_nonoverlapping(user.as_ptr(), user.len());
        }
    }
    TRUE
}

/// Opens a program as another user, in its own console. `lsass.exe` does it, because nobody else
/// can act as another one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessWithLogonW(
    name: *const u16,
    domain: *const u16,
    password: *const u16,
    _logon: u32,
    program: *const u16,
    line: *const u16,
    flags: u32,
    variables: *const u16,
    folder: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    const INTERACTIVE: u32 = 2;
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    const USE_SHOW: u32 = 1;
    const SHOW_NORMAL: u32 = 1;
    if name.is_null() || result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let (name, domain, password, program, line, folder, startup) = unsafe {
        (
            wide(name),
            optional_text(domain),
            optional_text(password),
            optional_text(program),
            optional_text(line),
            optional_text(folder),
            startup.as_ref(),
        )
    };
    let environment = match variables.is_null() {
        // Those of its user.
        true => Vec::new(),
        // SAFETY: the same.
        false if flags & UNICODE_ENVIRONMENT != 0 => unsafe { environment::copy(variables) },
        // SAFETY: the same.
        false => unsafe { environment::copy_narrow(variables.cast()) },
    };
    let show = startup.filter(|startup| startup.flags & USE_SHOW != 0);
    let show = show.map_or(SHOW_NORMAL, |startup| startup.show[0].into());
    let opened = (|| {
        let name = name_in(name, domain)?;
        let program = match program {
            [] => process::program_of(line).ok_or(error::FILE_NOT_FOUND)?,
            program => process::full(program),
        };
        let line = match line {
            [] => alloc::format!("\"{}\"", text(&program)),
            line => text(line),
        };
        let folder = match folder {
            [] => &[b'.' as u16][..],
            folder => folder,
        };
        let environment: Vec<u8> = environment
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        let request = Parts::default()
            .text(&name)
            .text(&text(password))
            .number(INTERACTIVE)
            .text(&text(&program))
            .text(&line)
            .text(&text(&process::full(folder)))
            .put(&environment)
            .number(flags)
            .number(show);
        let answer = ask(operation::RUN, request)?;
        let mut answer = Reader(&answer);
        let (process, thread) = (answer.number()?, answer.number()?);
        Ok(ProcessInformation::new(
            [process, thread],
            [answer.small()?, answer.small()?],
        ))
    })();
    match opened {
        Ok(opened) => {
            // SAFETY: the caller guarantees it.
            unsafe { *result = opened };
            TRUE
        }
        Err(error) => fail(error),
    }
}

// --- `netapi32`: the users ---

/// With the numbers that `netapi32` has for the same.
fn net(result: Result) -> u32 {
    const USER_EXISTS: u32 = 2224;
    const LAST_ADMINISTRATOR: u32 = 2452;
    match code(result) {
        wrong::USER_EXISTS => USER_EXISTS,
        wrong::LAST_ADMINISTRATOR => LAST_ADMINISTRATOR,
        code => code,
    }
}

unsafe fn check_computer(computer: *const u16) -> Result {
    // SAFETY: the caller guarantees it.
    match is_this(unsafe { optional_text(computer) }) {
        true => Ok(()),
        false => Err(error::NOT_SUPPORTED),
    }
}

/// A name that has to be there.
unsafe fn name_at(name: *const u16) -> Result<String> {
    match name.is_null() {
        true => Err(error::INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        false => Ok(text(unsafe { wide(name) })),
    }
}

/// The options as Windows gives them.
fn flags_of(user: &User) -> u32 {
    const SCRIPT: u32 = 1;
    const WITHOUT_PASSWORD: u32 = 0x20;
    const NORMAL: u32 = 0x200;
    let none = match user.flags & flag::NO_PASSWORD {
        0 => 0,
        _ => WITHOUT_PASSWORD,
    };
    SCRIPT | NORMAL | none | user.flags & flag::ALL
}

/// `USER_INFO_*`.
fn put_user(table: &mut Table, level: u32, user: &User, all: &Listed) -> Result {
    const FOREVER: u32 = u32::MAX;
    const USERS: u32 = 513;
    const WEEK: u32 = 168;
    let kind = match all.is_administrator(user) {
        true => 2,
        false => 1,
    };
    let now = crate::time::unix_seconds();
    let age = now.saturating_sub(user.password_set) as u32;
    let put = |table: &mut Table, text: &str| table.text(Some(&units(text)), false);
    put(table, &user.name);
    match level {
        0 => {}
        1..=4 => {
            // The password is never said.
            table.data(&[]);
            table.number(age);
            table.number(kind);
            put(table, &user.home);
            put(table, &user.comment);
            table.number(flags_of(user));
            put(table, &user.script);
            if level > 1 {
                table.number(0);
                put(table, &user.full_name);
                (0..3).for_each(|_| put(table, ""));
                for number in [user.last_logon as u32, 0, FOREVER, FOREVER, WEEK] {
                    table.number(number);
                }
                table.data(&[0xFF; 21]);
                (0..2).for_each(|_| table.number(0));
                put(table, r"\\*");
                (0..2).for_each(|_| table.number(0));
            }
            if level > 2 {
                match level {
                    3 => table.number(user.id),
                    _ => table.data(&user.sid()),
                }
                table.number(USERS);
                (0..2).for_each(|_| put(table, ""));
                table.number((user.flags & flag::MUST_CHANGE != 0).into());
            }
        }
        10 | 11 => {
            put(table, &user.comment);
            put(table, "");
            put(table, &user.full_name);
            if level == 11 {
                [kind, 0, age].into_iter().for_each(|one| table.number(one));
                put(table, &user.home);
                put(table, "");
                for number in [user.last_logon as u32, 0, 0, 0] {
                    table.number(number);
                }
                put(table, r"\\*");
                table.number(0);
                put(table, "");
                [FOREVER, WEEK]
                    .into_iter()
                    .for_each(|one| table.number(one));
                table.data(&[0xFF; 21]);
                table.number(0);
            }
        }
        20 | 23 => {
            put(table, &user.full_name);
            put(table, &user.comment);
            table.number(flags_of(user));
            match level {
                20 => table.number(user.id),
                _ => table.data(&user.sid()),
            }
        }
        _ => return Err(INVALID_LEVEL),
    }
    table.end();
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserEnum(
    computer: *const u16,
    level: u32,
    _filter: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    resume: *mut u32,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let (all, mut table) = (listed()?, Table::default());
            for user in &all.users {
                put_user(&mut table, level, user, &all)?;
            }
            give_all(table, all.users.len(), target, [read, total], resume)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        *target = core::ptr::null_mut();
        check_computer(computer).and_then(|()| {
            let (all, mut table) = (listed()?, Table::default());
            let user = all.user(&name_at(name)?).ok_or(wrong::NO_SUCH_USER)?;
            put_user(&mut table, level, user, &all)?;
            table.give(target)
        })
    })
}

/// What a structure from `USER_INFO_1` to `USER_INFO_4` says, over what there was, and the password
/// if it has one.
unsafe fn read_user(block: *const u8, level: u32, user: &mut User) -> Option<String> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text_at = |at| text(text_field(block, at));
        let set = |at: usize, target: &mut String| {
            // What is null stays as it was.
            if !field::<*const u16>(block, at).is_null() {
                *target = text_at(at);
            }
        };
        set(0, &mut user.name);
        set(24, &mut user.home);
        set(32, &mut user.comment);
        user.flags = field::<u32>(block, 40) & flag::ALL;
        set(48, &mut user.script);
        if level > 1 {
            set(64, &mut user.full_name);
        }
        let expired = match level {
            3 => Some(176),
            4 => Some(184),
            _ => None,
        };
        if expired.is_some_and(|at| field::<u32>(block, at) != 0) {
            user.flags |= flag::MUST_CHANGE;
        }
        (!field::<*const u16>(block, 8).is_null()).then(|| text_at(8))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserAdd(
    computer: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        if !wrong.is_null() {
            *wrong = 0;
        }
        check_computer(computer).and_then(|()| {
            if !(1..=4).contains(&level) {
                return Err(INVALID_LEVEL);
            }
            let mut user = User::default();
            let password = read_user(block, level, &mut user).unwrap_or_default();
            let request = user.put(Parts::default()).number(1u32).text(&password);
            change(operation::ADD_USER, request)
        })
    })
}

fn set_password(name: &str, password: &str) -> Result {
    let request = Parts::default().text(name).number(1u32).text(password);
    change(operation::SET_PASSWORD, request)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserSetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        if !wrong.is_null() {
            *wrong = 0;
        }
        check_computer(computer).and_then(|()| {
            let name = name_at(name)?;
            // It may have just changed from another program.
            *LAST.lock() = None;
            let all = listed()?;
            let mut user = all.user(&name).ok_or(wrong::NO_SUCH_USER)?.clone();
            let field_text = || text(text_field(block, 0));
            let mut password = None;
            match level {
                0 => user.name = field_text(),
                1..=4 => password = read_user(block, level, &mut user),
                1003 => return set_password(&name, &field_text()),
                1006 => user.home = field_text(),
                1007 => user.comment = field_text(),
                1008 => {
                    let kept = user.flags & flag::MUST_CHANGE;
                    user.flags = field::<u32>(block, 0) & flag::ALL | kept;
                }
                1009 => user.script = field_text(),
                1011 => user.full_name = field_text(),
                _ => return Err(INVALID_LEVEL),
            }
            user.flags &= flag::ALL;
            // The password first: it takes away the mark for changing it.
            if let Some(password) = password {
                set_password(&name, &password)?;
            }
            let request = user.put(Parts::default().text(&name));
            change(operation::SET_USER, request)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserDel(computer: *const u16, name: *const u16) -> u32 {
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let name = name_at(name)?;
            change(operation::DELETE_USER, Parts::default().text(&name))
        })
    })
}

/// For whoever knows the old one. Without a name, its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserChangePassword(
    computer: *const u16,
    name: *const u16,
    old: *const u16,
    new: *const u16,
) -> u32 {
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let name = match name.is_null() {
                true => own_name(),
                false => name_at(name)?,
            };
            let (old, new) = (text(optional_text(old)), text(optional_text(new)));
            let request = Parts::default().text(&name).text(&old).text(&new);
            change(operation::CHANGE_PASSWORD, request)
        })
    })
}

fn rules() -> Result<Rules> {
    Rules::take(&mut Reader(&ask(operation::RULES, Parts::default())?))
}

/// Changes what passwords have to be like, and what happens with the wrong ones. Each level has its
/// numbers, and those from 1000 on, only one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserModalsSet(
    computer: *const u16,
    level: u32,
    given: *const u32,
    wrong: *mut u32,
) -> u32 {
    const FOREVER: u32 = u32::MAX;
    if given.is_null() {
        return error::INVALID_PARAMETER;
    }
    let numbers = |count| {
        // SAFETY: the caller guarantees that there are as many as the level has.
        unsafe { core::slice::from_raw_parts(given, count) }
    };
    let limit = |seconds: u32| if seconds == FOREVER { 0 } else { seconds };
    let set = || -> Result {
        // SAFETY: the caller guarantees it.
        unsafe { check_computer(computer)? };
        let mut new = rules()?;
        match level {
            0 => {
                let given = numbers(5);
                new.minimum_length = given[0];
                new.longest_age = limit(given[1]);
                new.shortest_age = given[2];
                new.history = given[4];
            }
            3 => {
                let given = numbers(3);
                (new.closed_for, new.forgotten_after) = (limit(given[0]), given[1]);
                new.tries = given[2];
            }
            1001 => new.minimum_length = numbers(1)[0],
            1002 => new.longest_age = limit(numbers(1)[0]),
            1003 => new.shortest_age = numbers(1)[0],
            1005 => new.history = numbers(1)[0],
            _ => return Err(INVALID_LEVEL),
        }
        ask(operation::SET_RULES, new.put(Parts::default())).map(drop)
    };
    let result = set();
    if result == Err(error::INVALID_PARAMETER) && !wrong.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *wrong = 0 };
    }
    net(result)
}

/// How the passwords have to be: as they want. `lsass.exe` makes whoever fails wait.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserModalsGet(
    computer: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    const FOREVER: u32 = u32::MAX;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let mut table = Table::default();
            let rules = rules()?;
            let limit = |seconds: u32| if seconds == 0 { FOREVER } else { seconds };
            match level {
                0 => [
                    rules.minimum_length,
                    limit(rules.longest_age),
                    rules.shortest_age,
                    FOREVER,
                    rules.history,
                ]
                .map(|one| table.number(one))
                .len(),
                2 => {
                    table.text(Some(&units(COMPUTER)), false);
                    let sid = sid_of(0);
                    // That of the computer is the same without the last number.
                    let mut own = sid[..sid.len() - 4].to_vec();
                    own[1] -= 1;
                    table.data(&own);
                    0
                }
                3 => [limit(rules.closed_for), rules.forgotten_after, rules.tries]
                    .map(|one| table.number(one))
                    .len(),
                _ => return Err(INVALID_LEVEL),
            };
            table.end();
            table.give(target)
        })
    })
}

// --- The groups ---

fn put_group(table: &mut Table, level: u32, group: &Group) -> Result {
    table.text(Some(&units(&group.name)), false);
    match level {
        0 => {}
        1 => table.text(Some(&units(&group.comment)), false),
        1002 => return Err(INVALID_LEVEL),
        _ => return Err(INVALID_LEVEL),
    }
    Ok(())
}

/// Gives groups, one after another.
unsafe fn give_groups<'a>(
    groups: impl Iterator<Item = &'a Group>,
    level: u32,
    target: *mut *mut u8,
    counts: [*mut u32; 2],
    resume: *mut u32,
) -> Result {
    let (mut table, mut count) = (Table::default(), 0);
    for group in groups {
        put_group(&mut table, level, group)?;
        count += 1;
    }
    // SAFETY: the caller guarantees it.
    unsafe { give_all(table, count, target, counts, resume) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupEnum(
    computer: *const u16,
    level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    _resume: *mut u64,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let (all, none) = (listed()?, core::ptr::null_mut());
            give_groups(all.groups.iter(), level, target, [read, total], none)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetLocalGroups(
    computer: *const u16,
    name: *const u16,
    level: u32,
    _flags: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            if level != 0 {
                return Err(INVALID_LEVEL);
            }
            let (all, none) = (listed()?, core::ptr::null_mut());
            let sid = all.user(&user_at(name)?).ok_or(wrong::NO_SUCH_USER)?.sid();
            give_groups(all.groups_of(&sid), level, target, [read, total], none)
        })
    })
}

/// A name that may have its computer in front.
unsafe fn user_at(name: *const u16) -> Result<String> {
    // SAFETY: the caller guarantees it.
    let whole = unsafe { name_at(name) }?;
    match whole.split_once('\\') {
        None => Ok(whole),
        Some((computer, name)) if is_this(&units(computer)) => Ok(name.into()),
        Some(_) => Err(wrong::NO_SUCH_USER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupGetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let (all, mut table) = (listed()?, Table::default());
            let group = all.group(&name_at(name)?).ok_or(wrong::NO_SUCH_GROUP)?;
            put_group(&mut table, level, group)?;
            table.give(target)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupAdd(
    computer: *const u16,
    level: u32,
    block: *const u8,
    _wrong: *mut u32,
) -> u32 {
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let comment = match level {
                0 => String::new(),
                1 => text(text_field(block, 8)),
                _ => return Err(INVALID_LEVEL),
            };
            let request = Parts::default().text(&text(text_field(block, 0)));
            change(operation::ADD_GROUP, request.text(&comment))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupSetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    block: *const u8,
    _wrong: *mut u32,
) -> u32 {
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let name = name_at(name)?;
            let all = listed()?;
            let group = all.group(&name).ok_or(wrong::NO_SUCH_GROUP)?;
            let first = text(text_field(block, 0));
            let (new, comment) = match level {
                0 => (first, group.comment.clone()),
                // As in Windows, the name does not count here.
                1 => (group.name.clone(), text(text_field(block, 8))),
                1002 => (group.name.clone(), first),
                _ => return Err(INVALID_LEVEL),
            };
            let request = Parts::default().text(&name).text(&new).text(&comment);
            change(operation::SET_GROUP, request)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupDel(computer: *const u16, name: *const u16) -> u32 {
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let request = Parts::default().text(&name_at(name)?);
            change(operation::DELETE_GROUP, request)
        })
    })
}

/// `LOCALGROUP_MEMBERS_INFO_*`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupGetMembers(
    computer: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    _resume: *mut u64,
) -> u32 {
    const UNKNOWN: u32 = 8;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let (all, mut table) = (listed()?, Table::default());
            let group = all.group(&name_at(name)?).ok_or(wrong::NO_SUCH_GROUP)?;
            for sid in &group.members {
                let found = name_of(sid);
                let kind = found.as_ref().map_or(UNKNOWN, |found| found.2);
                let (name, domain) =
                    found.map_or_else(Default::default, |found| (found.0, found.1));
                let whole = units(&alloc::format!("{domain}\\{name}"));
                match level {
                    0 => table.data(sid),
                    1 | 2 => {
                        table.data(sid);
                        table.number(kind);
                        let short = units(&name);
                        table.text(Some(if level == 1 { &short } else { &whole }), false);
                    }
                    3 => table.text(Some(&whole), false),
                    _ => return Err(INVALID_LEVEL),
                }
            }
            let none = core::ptr::null_mut();
            give_all(table, group.members.len(), target, [read, total], none)
        })
    })
}

/// The identifiers that a list of `LOCALGROUP_MEMBERS_INFO_0` or `_3` says.
unsafe fn members_at(level: u32, block: *const u8, count: u32) -> Result<Vec<Vec<u8>>> {
    let one = |index: u32| {
        // SAFETY: the caller guarantees it.
        unsafe {
            let at = index as usize * 8;
            match level {
                0 => Ok(crate::security::bytes(field(block, at)).to_vec()),
                3 => {
                    let name = text(text_field(block, at));
                    let (computer, name) = name.split_once('\\').unwrap_or(("", &name));
                    let found = match is_this(&units(computer)) {
                        true => sid_by_name(name),
                        false => None,
                    };
                    found.map(|found| found.0).ok_or(wrong::NO_SUCH_MEMBER)
                }
                _ => Err(INVALID_LEVEL),
            }
        }
    };
    (0..count).map(one).collect()
}

/// Adds or takes away some members.
unsafe fn change_members(
    (computer, name): (*const u16, *const u16),
    what: u64,
    members: impl FnOnce() -> Result<Vec<Vec<u8>>>,
) -> u32 {
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let name = name_at(name)?;
            for sid in members()? {
                change(what, Parts::default().text(&name).put(&sid))?;
            }
            Ok(())
        })
    })
}

macro_rules! members {
    ($($many:ident $one:ident => $what:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $many(
            computer: *const u16,
            name: *const u16,
            level: u32,
            block: *const u8,
            count: u32,
        ) -> u32 {
            if block.is_null() && count > 0 {
                return error::INVALID_PARAMETER;
            }
            // SAFETY: the caller guarantees it.
            unsafe {
                let members = || members_at(level, block, count);
                change_members((computer, name), operation::$what, members)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $one(
            computer: *const u16,
            name: *const u16,
            sid: *const u8,
        ) -> u32 {
            if sid.is_null() {
                return error::INVALID_PARAMETER;
            }
            // SAFETY: the caller guarantees it.
            unsafe {
                let members = || Ok(alloc::vec![crate::security::bytes(sid).to_vec()]);
                change_members((computer, name), operation::$what, members)
            }
        }
    )* };
}

members! {
    NetLocalGroupAddMembers NetLocalGroupAddMember => ADD_MEMBER
    NetLocalGroupDelMembers NetLocalGroupDelMember => DELETE_MEMBER
}

/// Leaves only those. First the new ones, so that there is always an administrator.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetLocalGroupSetMembers(
    computer: *const u16,
    name: *const u16,
    level: u32,
    block: *const u8,
    count: u32,
) -> u32 {
    if block.is_null() && count > 0 {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            let (name, wanted) = (name_at(name)?, members_at(level, block, count)?);
            *LAST.lock() = None;
            let all = listed()?;
            let group = all.group(&name).ok_or(wrong::NO_SUCH_GROUP)?;
            let request = |sid: &[u8]| Parts::default().text(&name).put(sid);
            for sid in wanted.iter().filter(|sid| !group.has(sid)) {
                change(operation::ADD_MEMBER, request(sid))?;
            }
            for sid in group.members.iter().filter(|sid| !wanted.contains(sid)) {
                change(operation::DELETE_MEMBER, request(sid))?;
            }
            Ok(())
        })
    })
}

/// The groups of a domain: here every account is in `None`, and only there.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetGroups(
    computer: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
) -> u32 {
    /// It is always on.
    const ATTRIBUTES: u32 = 7;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    net(unsafe {
        check_computer(computer).and_then(|()| {
            listed()?.user(&name_at(name)?).ok_or(wrong::NO_SUCH_USER)?;
            let mut table = Table::default();
            table.text(Some(&units("None")), false);
            match level {
                0 => {}
                1 => table.number(ATTRIBUTES),
                _ => return Err(INVALID_LEVEL),
            }
            table.end();
            give_all(table, 1, target, [read, total], core::ptr::null_mut())
        })
    })
}
