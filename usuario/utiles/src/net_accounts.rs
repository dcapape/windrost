//! `net user`, `net localgroup` and `net accounts`: the accounts of this computer. They only use the
//! functions that Windows has for it (`netapi32`).

use crate::net::{done, more_help, syntax, system_error, system_error_text, user_name};
use crate::net_folders::ask_password;
use ordenes::line::wide;
use ordenes::net_api::*;
use ordenes::{Failure, Result, accounts, say};
use std::ptr::{null, null_mut};

const NOT_SUPPORTED: u32 = 50;
const BAD_PASSWORD: u32 = 86;
const NO_MAPPING: u32 = 1332;
const NO_SUCH_GROUP: u32 = 1376;
const NO_SUCH_MEMBER: u32 = 1387;
const NO_SUCH_USER: u32 = 2221;

fn check(error: u32) -> Result {
    match error {
        0 => Ok(()),
        NO_SUCH_USER => Err(more_help("The user name could not be found.", NO_SUCH_USER)),
        2224 => Err(more_help("The account already exists.", 2224)),
        2245 => Err(more_help(
            "The password does not meet the password policy requirements. Check the minimum \
             password length, password complexity and password history requirements.",
            2245,
        )),
        error => Err(system_error(error)),
    }
}

/// The names that one of the functions that give many gives.
fn names(
    size: usize,
    ask: impl FnOnce(*mut *mut u8, *mut u32, *mut u32) -> u32,
) -> Result<Vec<String>> {
    let (mut target, mut count, mut total) = (null_mut(), 0, 0);
    let error = ask(&mut target, &mut count, &mut total);
    let block = Block(target);
    check(error)?;
    // SAFETY: each one has `size` bytes, and its name goes first.
    let name =
        |at: u32| unsafe { text(block.0.add(at as usize * size).cast::<*const u16>().read()) };
    let mut names: Vec<String> = (0..count).map(name).collect();
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

fn is(argument: &str, name: &str) -> bool {
    argument.eq_ignore_ascii_case(name)
}

/// What goes after `/name:`.
fn option<'a>(argument: &'a str, name: &str) -> Option<&'a str> {
    let (start, value) = argument.split_once(':')?;
    is(start, name).then_some(value)
}

fn yes_or_no(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "yes" | "y" => Some(true),
        "no" | "n" => Some(false),
        _ => None,
    }
}

fn title(what: &str) {
    say!("\r\n{what} for \\\\{}\r\n", comun::COMPUTER);
    say!("{}", "-".repeat(79));
}

/// In three columns, as Windows.
fn columns(names: &[String]) {
    for row in names.chunks(3) {
        let row: String = row.iter().map(|name| format!("{name:25}")).collect();
        say!("{}", row.trim_end());
    }
}

fn password_of(given: &str) -> Result<String> {
    if given != "*" {
        return Ok(given.into());
    }
    let first = ask_password("Type a password for the user: ")?;
    match ask_password("Retype the password to confirm: ")? == first {
        true => Ok(first),
        false => Err(system_error_text(
            BAD_PASSWORD,
            "The passwords do not match.",
        )),
    }
}

// --- net user ---

/// What is asked to change, and nothing of what is not said.
#[derive(Default)]
struct Changes {
    active: Option<bool>,
    can_change: Option<bool>,
    must_change: Option<bool>,
    comment: Option<String>,
    full_name: Option<String>,
    home: Option<String>,
    script: Option<String>,
}

impl Changes {
    fn read(options: &[&String]) -> Result<Self> {
        let mut changes = Self::default();
        for one in options {
            let wrong = || syntax("USER");
            let truth = |value: &str| yes_or_no(value).map(Some).ok_or_else(wrong);
            let as_text = |value: &str| Some(value.to_owned());
            if let Some(value) = option(one, "/active") {
                changes.active = truth(value)?;
            } else if let Some(value) = option(one, "/passwordchg") {
                changes.can_change = truth(value)?;
            } else if let Some(value) = option(one, "/logonpasswordchg") {
                changes.must_change = truth(value)?;
            } else if let Some(value) =
                option(one, "/comment").or_else(|| option(one, "/usercomment"))
            {
                changes.comment = as_text(value);
            } else if let Some(value) = option(one, "/fullname") {
                changes.full_name = as_text(value);
            } else if let Some(value) = option(one, "/homedir") {
                changes.home = as_text(value);
            } else if let Some(value) = option(one, "/scriptpath") {
                changes.script = as_text(value);
            } else if option(one, "/expires").is_some_and(|value| is(value, "never"))
                || option(one, "/times").is_some_and(|value| is(value, "all"))
            {
                // They always are like that.
            } else if [
                "/expires",
                "/times",
                "/profilepath",
                "/workstations",
                "/passwordreq",
            ]
            .iter()
            .any(|name| option(one, name).is_some())
            {
                return Err(system_error(NOT_SUPPORTED));
            } else {
                return Err(wrong());
            }
        }
        Ok(changes)
    }

    /// Calls it with the structure changed. The texts last until it ends.
    fn apply(&self, info: &mut UserInfo, act: impl FnOnce(*const u8) -> u32) -> Result {
        let texts = [&self.comment, &self.full_name, &self.home, &self.script];
        let texts = texts.map(|one| one.as_deref().map(wide));
        let [comment, full_name, home, script] = &texts;
        for (given, target) in [
            (comment, &mut info.comment),
            (full_name, &mut info.full_name),
            (home, &mut info.home),
            (script, &mut info.script),
        ] {
            if let Some(given) = given {
                *target = given.as_ptr();
            }
        }
        for (given, flag) in [
            (self.active.map(|one| !one), DISABLED),
            (self.can_change.map(|one| !one), CANNOT_CHANGE),
        ] {
            match given {
                Some(true) => info.flags |= flag,
                Some(false) => info.flags &= !flag,
                None => {}
            }
        }
        if let Some(must) = self.must_change {
            info.is_expired = must.into();
            /// What it already had is also among the options.
            const EXPIRED: u32 = 0x80_0000;
            info.flags &= !EXPIRED;
        }
        check(act((&raw const *info).cast()))
    }
}

fn info_of(name: &str) -> Result<Block> {
    let mut target = null_mut();
    // SAFETY: the name ends in a null, and the block goes to `target`.
    let error = unsafe { NetUserGetInfo(null(), wide(name).as_ptr(), 3, &mut target) };
    let block = Block(target);
    check(error)?;
    Ok(block)
}

/// Seconds since 1970, in universal time.
fn date(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // From the days since the first of March of the year zero.
    let days = days + 719_468;
    let era = days / 146_097;
    let of_era = days % 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (rest / 3600, rest / 60 % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

fn show_user(name: &str) -> Result<u8> {
    let block = info_of(name)?;
    // SAFETY: with level 3 it is this structure, and it lives as long as the block.
    let info = unsafe { &*block.0.cast::<UserInfo>() };
    // SAFETY: the texts of the structure are valid.
    let text = |from| unsafe { text(from) };
    let line = |what: &str, value: &str| say!("{}", format!("{what:29}{value}").trim_end());
    let answer = |is_it: bool| if is_it { "Yes" } else { "No" };
    line("User name", &text(info.name));
    line("Full Name", &text(info.full_name));
    line("Comment", &text(info.comment));
    line("Account active", answer(info.flags & DISABLED == 0));
    line("Account expires", "Never");
    say!("");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let set = now
        .map_or(0, |now| now.as_secs())
        .saturating_sub(info.password_age.into());
    let has_password = info.flags & WITHOUT_PASSWORD == 0;
    let set = match (has_password, set) {
        (false, _) | (_, 0) => "Never".into(),
        (true, set) => date(set),
    };
    line("Password last set", &set);
    line("Password required", answer(has_password));
    line(
        "User may change password",
        answer(info.flags & CANNOT_CHANGE == 0),
    );
    say!("");
    line("Logon script", &text(info.script));
    line("Home directory", &text(info.home));
    let last = match info.last_logon {
        0 => "Never".into(),
        last => date(last.into()),
    };
    line("Last logon", &last);
    say!("");
    let wide_name = wide(name);
    let groups = names(size_of::<*const u16>(), |target, read, total| {
        // SAFETY: the name ends in a null, and the pointers are valid.
        unsafe { NetUserGetLocalGroups(null(), wide_name.as_ptr(), 0, 0, target, ALL, read, total) }
    })?;
    let groups: String = groups.iter().map(|group| format!("*{group:21}")).collect();
    line("Local Group Memberships", &groups);
    done()
}

fn add_user(name: &str, password: Option<&String>, changes: &Changes) -> Result<u8> {
    let password = password.map(|given| password_of(given)).transpose()?;
    let (wide_name, password) = (wide(name), wide(&password.unwrap_or_default()));
    // SAFETY: with zeros, all its pointers are null.
    let mut info: UserInfo = unsafe { std::mem::zeroed() };
    info.name = wide_name.as_ptr();
    info.password = password.as_ptr();
    info.kind = 1;
    info.flags = SCRIPT | NORMAL | NEVER_EXPIRES;
    info.expires = ALL;
    // SAFETY: it is a `USER_INFO_3`.
    changes.apply(&mut info, |info| unsafe {
        NetUserAdd(null(), 3, info, null_mut())
    })?;
    // `net` puts it among the users, which the function does not do.
    change_member("Users", name, true)?;
    done()
}

fn set_password(name: &str, password: &str) -> Result {
    let (name, password) = (wide(name), wide(password));
    let one = password.as_ptr();
    // SAFETY: `USER_INFO_1003` is a pointer to a text.
    check(unsafe {
        let one = (&raw const one).cast();
        NetUserSetInfo(null(), name.as_ptr(), 1003, one, null_mut())
    })
}

fn set_user(name: &str, password: Option<&String>, options: &[&String]) -> Result<u8> {
    let changes = Changes::read(options)?;
    if let Some(given) = password {
        // First, whether it exists: it is not worth asking for a password.
        info_of(name)?;
        set_password(name, &password_of(given)?)?;
    }
    if !options.is_empty() {
        let block = info_of(name)?;
        // SAFETY: with level 3 it is this structure, and nobody else uses the block.
        let info = unsafe { &mut *block.0.cast::<UserInfo>() };
        info.password = null();
        let name = wide(name);
        // SAFETY: the same.
        changes.apply(info, |info| unsafe {
            NetUserSetInfo(null(), name.as_ptr(), 3, info, null_mut())
        })?;
    }
    done()
}

/// What goes without a bar, and the options.
fn split(arguments: &[String]) -> (Vec<&String>, Vec<&String>) {
    arguments.iter().partition(|one| !one.starts_with('/'))
}

pub fn user(arguments: &[String]) -> Result<u8> {
    let (plain, mut options) = split(arguments);
    let mut take = |name: &str| {
        let before = options.len();
        options.retain(|one| !is(one, name));
        options.len() != before
    };
    let (adds, deletes) = (take("/add"), take("/delete") || take("/del"));
    match (&plain[..], adds, deletes) {
        ([], false, false) if options.is_empty() => {
            let all = names(size_of::<*const u16>(), |target, read, total| {
                // SAFETY: the pointers are valid.
                unsafe { NetUserEnum(null(), 0, 0, target, ALL, read, total, null_mut()) }
            })?;
            title("User accounts");
            columns(&all);
            done()
        }
        ([name], false, false) if options.is_empty() => show_user(name),
        ([name], true, false) => add_user(name, None, &Changes::read(&options)?),
        ([name, password], true, false) => {
            add_user(name, Some(password), &Changes::read(&options)?)
        }
        ([name], false, true) if options.is_empty() => {
            // SAFETY: the name ends in a null.
            check(unsafe { NetUserDel(null(), wide(name).as_ptr()) })?;
            done()
        }
        ([name], false, false) => set_user(name, None, &options),
        ([name, password], false, false) => set_user(name, Some(password), &options),
        _ => Err(syntax("USER")),
    }
}

/// Whether the others can come in with the name of whoever uses this.
pub fn has_password() -> Result<bool> {
    let block = info_of(&user_name())?;
    // SAFETY: with level 3 it is this structure.
    Ok(unsafe { (*block.0.cast::<UserInfo>()).flags & WITHOUT_PASSWORD == 0 })
}

// --- net localgroup ---

fn no_such_group(error: u32) -> Result {
    match error {
        2220 | NO_SUCH_GROUP => Err(system_error_text(
            NO_SUCH_GROUP,
            "The specified local group does not exist.",
        )),
        error => check(error),
    }
}

fn change_member(group: &str, member: &str, is_added: bool) -> Result {
    let missing = || -> Failure {
        more_help(
            &format!("There is no such global user or group: {member}."),
            3783,
        )
    };
    let sid = accounts::account(member).ok_or_else(missing)?;
    let (group, one) = (wide(group), sid.as_ptr());
    let one = (&raw const one).cast();
    // SAFETY: `LOCALGROUP_MEMBERS_INFO_0` is a pointer to an identifier.
    let error = unsafe {
        match is_added {
            true => NetLocalGroupAddMembers(null(), group.as_ptr(), 0, one, 1),
            false => NetLocalGroupDelMembers(null(), group.as_ptr(), 0, one, 1),
        }
    };
    match error {
        NO_MAPPING | NO_SUCH_MEMBER => Err(missing()),
        error => no_such_group(error),
    }
}

fn show_group(name: &str) -> Result<u8> {
    let (wide_name, mut target) = (wide(name), null_mut());
    // SAFETY: the name ends in a null, and the block goes to `target`.
    let error = unsafe { NetLocalGroupGetInfo(null(), wide_name.as_ptr(), 1, &mut target) };
    let block = Block(target);
    no_such_group(error)?;
    // SAFETY: with level 1 it is this structure, and its texts are valid.
    let (name, comment) = unsafe {
        let info = &*block.0.cast::<GroupInfo>();
        (text(info.name), text(info.comment))
    };
    let members = names(size_of::<*const u16>(), |target, read, total| {
        // SAFETY: the pointers are valid.
        unsafe {
            let name = wide_name.as_ptr();
            NetLocalGroupGetMembers(null(), name, 3, target, ALL, read, total, null_mut())
        }
    })?;
    say!("Alias name     {name}");
    say!("Comment        {comment}\r\n");
    say!("Members\r\n\r\n{}", "-".repeat(79));
    for member in &members {
        // Those of this computer go without it.
        let own = member.strip_prefix(&format!("{}\\", comun::COMPUTER));
        say!("{}", own.unwrap_or(member));
    }
    done()
}

pub fn local_group(arguments: &[String]) -> Result<u8> {
    let (plain, options) = split(arguments);
    let has = |name: &str| options.iter().any(|one| is(one, name));
    let (adds, deletes) = (has("/add"), has("/delete") || has("/del"));
    let comment = options.iter().find_map(|one| option(one, "/comment"));
    let known = usize::from(adds) + usize::from(deletes) + usize::from(comment.is_some());
    if known != options.len() {
        return Err(syntax("LOCALGROUP"));
    }
    match (&plain[..], adds, deletes, comment) {
        ([], false, false, None) => {
            let all = names(size_of::<*const u16>(), |target, read, total| {
                // SAFETY: the pointers are valid.
                unsafe { NetLocalGroupEnum(null(), 0, target, ALL, read, total, null_mut()) }
            })?;
            title("Aliases");
            all.iter().for_each(|name| say!("*{name}"));
            return done();
        }
        ([name], false, false, None) => return show_group(name),
        ([name], adds, false, comment) => {
            let (name, comment) = (wide(name), wide(comment.unwrap_or_default()));
            let info = GroupInfo {
                name: name.as_ptr(),
                comment: comment.as_ptr(),
            };
            let info = (&raw const info).cast();
            // SAFETY: it is a `LOCALGROUP_INFO_1`, and its texts last until the end.
            no_such_group(unsafe {
                match adds {
                    true => NetLocalGroupAdd(null(), 1, info, null_mut()),
                    false => NetLocalGroupSetInfo(null(), name.as_ptr(), 1, info, null_mut()),
                }
            })?;
        }
        ([name], false, true, None) => {
            // SAFETY: the name ends in a null.
            no_such_group(unsafe { NetLocalGroupDel(null(), wide(name).as_ptr()) })?;
        }
        ([name, members @ ..], adds, deletes, None) if adds != deletes => {
            for member in members {
                change_member(name, member, adds)?;
            }
        }
        _ => return Err(syntax("LOCALGROUP")),
    }
    done()
}

// --- net accounts ---

/// A rule that is changed: the level that it has in `NetUserModalsSet`, and its number.
#[derive(Debug, PartialEq)]
struct Rule(u32, u32);

/// What one of the options changes, or nothing if it is not one of them or its value is wrong.
fn rule(argument: &str) -> Option<Rule> {
    const LENGTH: u32 = 1001;
    const LONGEST: u32 = 1002;
    const SHORTEST: u32 = 1003;
    const HISTORY: u32 = 1005;
    let number = |name: &str| option(argument, name)?.parse::<u32>().ok();
    let days = |name: &str| number(name)?.checked_mul(86400);
    if option(argument, "/maxpwage").is_some_and(|value| is(value, "unlimited")) {
        return Some(Rule(LONGEST, ALL));
    }
    None.or_else(|| Some(Rule(LENGTH, number("/minpwlen")?)))
        .or_else(|| Some(Rule(LONGEST, days("/maxpwage").filter(|days| *days != 0)?)))
        .or_else(|| Some(Rule(SHORTEST, days("/minpwage")?)))
        .or_else(|| Some(Rule(HISTORY, number("/uniquepw")?)))
}

pub fn rules(arguments: &[String]) -> Result<u8> {
    if !arguments.is_empty() {
        // Nobody is ever thrown out at an hour.
        if arguments
            .iter()
            .any(|one| option(one, "/forcelogoff").is_some())
        {
            return Err(system_error(NOT_SUPPORTED));
        }
        // All of them have to be right before changing any.
        let all: Option<Vec<Rule>> = arguments.iter().map(|one| rule(one)).collect();
        for Rule(level, value) in all.ok_or_else(|| syntax("ACCOUNTS"))? {
            // SAFETY: those levels have only one number, which lasts until the end.
            check(unsafe { NetUserModalsSet(null(), level, &value, null_mut()) })?;
        }
        return done();
    }
    let read = |level: u32| -> Result<[u32; 3]> {
        let mut target = null_mut();
        // SAFETY: the block goes to `target`, and both have three numbers or more.
        unsafe {
            let error = NetUserModalsGet(null(), level, &mut target);
            let block = Block(target);
            check(error)?;
            Ok(block.0.cast::<[u32; 3]>().read())
        }
    };
    let ([shortest, longest, least], [lasts, window, tries]) = (read(0)?, read(3)?);
    let days = |seconds: u32| match seconds {
        ALL => "Unlimited".into(),
        seconds => (seconds / 86400).to_string(),
    };
    let line = |what: &str, value: String| say!("{what:54}{value}");
    line("Minimum password age (days):", days(least));
    line("Maximum password age (days):", days(longest));
    line("Minimum password length:", shortest.to_string());
    line("Lockout threshold:", tries.to_string());
    line("Lockout duration (minutes):", (lasts / 60).to_string());
    line(
        "Lockout observation window (minutes):",
        (window / 60).to_string(),
    );
    done()
}

#[cfg(test)]
mod tests {
    use super::{ALL, Rule, date, rule};

    #[test]
    fn rules() {
        assert_eq!(rule("/MinPwLen:10"), Some(Rule(1001, 10)));
        assert_eq!(rule("/maxpwage:2"), Some(Rule(1002, 172_800)));
        assert_eq!(rule("/maxpwage:unlimited"), Some(Rule(1002, ALL)));
        assert_eq!(rule("/minpwage:0"), Some(Rule(1003, 0)));
        assert_eq!(rule("/uniquepw:5"), Some(Rule(1005, 5)));
        for wrong in [
            "/minpwlen",
            "/minpwlen:",
            "/minpwlen:x",
            "/maxpwage:0",
            "/maxpwage:99999",
            "/other:1",
        ] {
            assert_eq!(rule(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01 00:00 UTC");
        assert_eq!(date(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(date(1_798_847_999), "2027-01-01 23:59 UTC");
    }
}
