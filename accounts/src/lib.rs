//! The accounts of this computer and their groups: what they are, and how `lsass.exe`, which keeps
//! them, and the other programs tell each other about them. What only the former needs is in
//! `model.rs` and `guard.rs`, without anything of Windows, so that it can be tested anywhere.

#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use comun::access;

#[cfg(feature = "keeper")]
pub mod guard;
#[cfg(feature = "keeper")]
pub mod model;
#[cfg(feature = "keeper")]
pub mod ntlm;
#[cfg(feature = "keeper")]
pub mod policy;
#[cfg(feature = "keeper")]
pub mod sealed;

/// The errors of Windows.
pub mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const ACCESS_DENIED: u32 = 5;
    pub const INVALID_DATA: u32 = 13;
    pub const WRONG_PASSWORD: u32 = 86;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const USER_EXISTS: u32 = 1316;
    pub const NO_SUCH_PRIVILEGE: u32 = 1313;
    pub const INVALID_SID: u32 = 1337;
    pub const LAST_ADMINISTRATOR: u32 = 1322;
    pub const LOGON_FAILURE: u32 = 1326;
    pub const RESTRICTION: u32 = 1327;
    pub const DISABLED: u32 = 1331;
    pub const SPECIAL_ACCOUNT: u32 = 1371;
    pub const NO_SUCH_GROUP: u32 = 1376;
    pub const NOT_A_MEMBER: u32 = 1377;
    pub const IS_A_MEMBER: u32 = 1378;
    pub const GROUP_EXISTS: u32 = 1379;
    /// It cannot sign in that way.
    pub const KIND_NOT_GRANTED: u32 = 1385;
    pub const NO_SUCH_MEMBER: u32 = 1387;
    pub const PASSWORD_EXPIRED: u32 = 1330;
    pub const PASSWORD_TOO_RECENT: u32 = 2246;
    pub const NO_SUCH_LOGON: u32 = 1312;
    pub const MUST_CHANGE: u32 = 1907;
    pub const LOCKED: u32 = 1909;
    pub const BAD_NAME: u32 = 2202;
    pub const NO_SUCH_USER: u32 = 2221;
    /// `NERR_PasswordTooShort`: any of the rules is not met.
    pub const PASSWORD_TOO_LONG: u32 = 2245;
}

/// What goes first in each request. The rest goes after it, in that order. Names do not distinguish
/// case.
pub mod operation {
    /// Nothing. It gives the users and the groups (`Listed`).
    pub const LIST: u64 = 1;
    /// (user, whether it has a password, password). The rest are only for administrators, except for
    /// those that say something else.
    pub const ADD_USER: u64 = 2;
    /// (name, user).
    pub const SET_USER: u64 = 3;
    /// (name, whether it has one, password).
    pub const SET_PASSWORD: u64 = 4;
    /// (name).
    pub const DELETE_USER: u64 = 5;
    /// (name, comment).
    pub const ADD_GROUP: u64 = 6;
    /// (name, new name, comment).
    pub const SET_GROUP: u64 = 7;
    /// (name).
    pub const DELETE_GROUP: u64 = 8;
    /// (group, identifier).
    pub const ADD_MEMBER: u64 = 9;
    /// (group, identifier).
    pub const DELETE_MEMBER: u64 = 10;
    /// (name, old one, new one). For anyone who knows the old one.
    pub const CHANGE_PASSWORD: u64 = 11;
    /// (name, password, kind). For anyone. It gives a handle with its credentials, already of the one
    /// that asks, and its folder.
    pub const SIGN_IN: u64 = 12;
    /// (name, password, program, line, folder, environment, options, show). For anyone. It opens a
    /// program as another user, and gives the handles of the process and its thread, and their numbers.
    pub const RUN: u64 = 13;
    /// Nothing. It gives the name of who goes in without being asked anything, if there is someone.
    /// Only for the system.
    pub const ALONE: u64 = 14;

    // The local policy. Changing it, and what is not for everybody, is for administrators.
    /// (identifier). It gives the names of the rights that were given to it, and how many first.
    pub const RIGHTS: u64 = 20;
    /// (identifier, how many, names).
    pub const ADD_RIGHTS: u64 = 21;
    /// (identifier, whether it is all of them, how many, names).
    pub const REMOVE_RIGHTS: u64 = 22;
    /// (name of a right, or nothing for any). It gives the identifiers, one after another.
    pub const WITH_RIGHT: u64 = 23;
    /// Nothing. It gives `Rules`. For anyone.
    pub const RULES: u64 = 24;
    /// `Rules`.
    pub const SET_RULES: u64 = 25;
    /// (name). It gives the data, when it was set, whether there is one before, that one and when.
    pub const SECRET: u64 = 26;
    /// (name, whether there is data, data).
    pub const SET_SECRET: u64 = 27;

    // Whoever is signed in.
    /// Nothing. It gives how many there are and each `Logon`. Each one sees only its own, unless it is
    /// an administrator.
    pub const LOGONS: u64 = 30;
    /// (name, domain, challenge, response, package). For anyone: who comes in over the network with
    /// NTLM, as the program that it talks to has received it. It gives a handle with its credentials,
    /// already of the one that asks, and the key of the conversation.
    pub const NETWORK_SIGN_IN: u64 = 31;
}

/// The options of an account, with the values of Windows (`UF_*`).
pub mod flag {
    pub const DISABLED: u32 = 2;
    /// It cannot change its own password.
    pub const CANNOT_CHANGE: u32 = 0x40;
    pub const NEVER_EXPIRES: u32 = 0x1_0000;
    /// It has to change it the first time that it signs in.
    pub const MUST_CHANGE: u32 = 0x80_0000;
    /// Those that can be given.
    pub const ALL: u32 = DISABLED | CANNOT_CHANGE | NEVER_EXPIRES | MUST_CHANGE;
    /// Only ours, and only in what is read: it has none.
    pub const NO_PASSWORD: u32 = 0x8000_0000;
}

/// The last part of the identifier of the user that windrost comes with. The others go after it.
pub const FIRST: u32 = 1000;

/// What fits in each thing, in units of UTF-16, as in Windows.
pub const MOST_NAME: usize = 20;
pub const MOST_COMMENT: usize = 256;
pub const MOST_PATH: usize = 260;
pub const MOST_PASSWORD: usize = 127;

/// A Win32 error.
pub type Answer<T = ()> = Result<T, u32>;

/// What passwords have to be like, and what happens with the wrong ones. The times are in seconds, and
/// zero is that there is no limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub minimum_length: u32,
    pub longest_age: u32,
    pub shortest_age: u32,
    /// How many of the last ones cannot be used again. They are not kept: only zero and one are
    /// possible, which is the one that there is.
    pub history: u32,
    /// After how many wrong ones nobody can sign in with that account for a while.
    pub tries: u32,
    pub closed_for: u32,
    /// Without any wrong one for that long, they are forgotten.
    pub forgotten_after: u32,
}

impl Default for Rules {
    /// Those of Windows 11.
    fn default() -> Self {
        Self {
            minimum_length: 0,
            longest_age: 0,
            shortest_age: 0,
            history: 0,
            tries: 10,
            closed_for: 600,
            forgotten_after: 600,
        }
    }
}

impl Rules {
    fn all(&self) -> [u32; 7] {
        [
            self.minimum_length,
            self.longest_age,
            self.shortest_age,
            self.history,
            self.tries,
            self.closed_for,
            self.forgotten_after,
        ]
    }

    pub fn put(&self, parts: Parts) -> Parts {
        self.all().into_iter().fold(parts, Parts::number)
    }

    /// Fails if they contradict each other.
    pub fn take(reader: &mut Reader) -> Answer<Self> {
        let mut next = || reader.small();
        let new = Self {
            minimum_length: next()?,
            longest_age: next()?,
            shortest_age: next()?,
            history: next()?,
            tries: next()?,
            closed_for: next()?,
            forgotten_after: next()?,
        };
        let is_age_wrong = new.longest_age != 0 && new.shortest_age >= new.longest_age;
        // Without a limit, it stays closed until an administrator opens it.
        let is_closed_wrong = new.closed_for != 0 && new.closed_for < new.forgotten_after;
        let is_wrong = new.minimum_length as usize > MOST_PASSWORD || new.history > 1;
        match is_age_wrong || is_closed_wrong || is_wrong {
            true => Err(error::INVALID_PARAMETER),
            false => Ok(new),
        }
    }
}

/// Somebody who has signed in, while some of its programs are open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Logon {
    /// The number that its credentials have (`AuthenticationId`).
    pub number: u64,
    pub user: String,
    pub sid: Vec<u8>,
    /// One of those of `LogonUser`.
    pub kind: u32,
    /// Who checked it: `NTLM`, `Negotiate`…
    pub package: String,
    pub session: u32,
    /// In units of 100 nanoseconds since 1601.
    pub when: u64,
}

impl Logon {
    pub fn put(&self, parts: Parts) -> Parts {
        let parts = parts.number(self.number).text(&self.user).put(&self.sid);
        let parts = parts.number(self.kind).text(&self.package);
        parts.number(self.session).number(self.when)
    }

    pub fn take(reader: &mut Reader) -> Answer<Self> {
        Ok(Self {
            number: reader.number()?,
            user: reader.text()?,
            sid: reader.take()?.to_vec(),
            kind: reader.small()?,
            package: reader.text()?,
            session: reader.small()?,
            when: reader.number()?,
        })
    }
}

/// Pieces one after another, each one with its size, as `kernel32.dll` sends them.
#[derive(Clone, Default)]
pub struct Parts(pub Vec<u8>);

impl Parts {
    pub fn put(mut self, part: &[u8]) -> Self {
        self.0.extend((part.len() as u32).to_le_bytes());
        self.0.extend(part);
        self
    }

    pub fn number(self, number: impl Into<u64>) -> Self {
        self.put(&number.into().to_le_bytes())
    }

    pub fn text(self, text: &str) -> Self {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        self.put(&bytes)
    }
}

/// The other way round. It fails if it is not what was expected.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self) -> Answer<&'a [u8]> {
        const INVALID: u32 = error::INVALID_DATA;
        let (size, rest) = self.0.split_first_chunk().ok_or(INVALID)?;
        let size = u32::from_le_bytes(*size) as usize;
        let (part, rest) = rest.split_at_checked(size).ok_or(INVALID)?;
        self.0 = rest;
        Ok(part)
    }

    pub fn number(&mut self) -> Answer<u64> {
        let bytes = self.take()?.try_into().map_err(|_| error::INVALID_DATA)?;
        Ok(u64::from_le_bytes(bytes))
    }

    pub fn small(&mut self) -> Answer<u32> {
        self.number()?.try_into().map_err(|_| error::INVALID_DATA)
    }

    pub fn text(&mut self) -> Answer<String> {
        let units = self.take()?.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|pair| u16::from_le_bytes(*pair)).collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct User {
    /// The last part of its identifier, which is never given to another one.
    pub id: u32,
    pub name: String,
    pub full_name: String,
    pub comment: String,
    /// Those of `flag`.
    pub flags: u32,
    /// Its folder, if it has one already.
    pub profile: String,
    /// What Windows opens when it signs in, and its folder in another place. They are only kept.
    pub script: String,
    pub home: String,
    /// In seconds since 1970, or zero.
    pub last_logon: u64,
    pub password_set: u64,
}

impl User {
    pub fn sid(&self) -> Vec<u8> {
        sid_of(self.id)
    }

    pub fn is_active(&self) -> bool {
        self.flags & flag::DISABLED == 0
    }

    pub fn put(&self, parts: Parts) -> Parts {
        parts
            .number(self.id)
            .text(&self.name)
            .text(&self.full_name)
            .text(&self.comment)
            .number(self.flags)
            .text(&self.profile)
            .text(&self.script)
            .text(&self.home)
            .number(self.last_logon)
            .number(self.password_set)
    }

    pub fn take(reader: &mut Reader) -> Answer<Self> {
        Ok(Self {
            id: reader.small()?,
            name: reader.text()?,
            full_name: reader.text()?,
            comment: reader.text()?,
            flags: reader.small()?,
            profile: reader.text()?,
            script: reader.text()?,
            home: reader.text()?,
            last_logon: reader.number()?,
            password_set: reader.number()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub sid: Vec<u8>,
    pub name: String,
    pub comment: String,
    /// Their identifiers.
    pub members: Vec<Vec<u8>>,
}

impl Group {
    pub fn has(&self, sid: &[u8]) -> bool {
        self.members.iter().any(|member| member == sid)
    }

    pub fn put(&self, parts: Parts) -> Parts {
        parts
            .put(&self.sid)
            .text(&self.name)
            .text(&self.comment)
            .put(&self.members.concat())
    }

    pub fn take(reader: &mut Reader) -> Answer<Self> {
        let sid = reader.take()?.to_vec();
        let (name, comment) = (reader.text()?, reader.text()?);
        let whole = reader.take()?;
        let members: Vec<Vec<u8>> = access::Sids(whole).map(<[u8]>::to_vec).collect();
        let is_whole = members.iter().map(Vec::len).sum::<usize>() == whole.len();
        match access::sid(&sid) == Some(&sid[..]) && is_whole {
            true => Ok(Self {
                sid,
                name,
                comment,
                members,
            }),
            false => Err(error::INVALID_DATA),
        }
    }
}

/// What anyone can know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub users: Vec<User>,
    pub groups: Vec<Group>,
}

impl Listed {
    /// Those of a windrost where nobody has touched anything.
    pub fn usual() -> Self {
        let group = |sid: &[u8], name: &str, comment: &str| Group {
            sid: sid.to_vec(),
            name: name.into(),
            comment: comment.into(),
            members: alloc::vec![access::USER.to_vec()],
        };
        let user = User {
            id: FIRST,
            name: "usuario".into(),
            flags: flag::NEVER_EXPIRES,
            profile: r"C:\Users\usuario".into(),
            ..User::default()
        };
        let administrators = "Administrators have complete and unrestricted access to the computer";
        let users = "Users are prevented from making accidental or intentional system-wide changes \
                     and can run most applications";
        Self {
            users: alloc::vec![user],
            groups: alloc::vec![
                group(access::ADMINISTRATORS, "Administrators", administrators),
                group(access::USERS, "Users", users),
            ],
        }
    }

    pub fn put(&self, parts: Parts) -> Parts {
        let parts = parts.number(self.users.len() as u64);
        let parts = self.users.iter().fold(parts, |parts, one| one.put(parts));
        let parts = parts.number(self.groups.len() as u64);
        self.groups.iter().fold(parts, |parts, one| one.put(parts))
    }

    pub fn take(reader: &mut Reader) -> Answer<Self> {
        let users = (0..reader.number()?).map(|_| User::take(reader));
        let users = users.collect::<Answer<_>>()?;
        let groups = (0..reader.number()?).map(|_| Group::take(reader));
        let groups = groups.collect::<Answer<_>>()?;
        Ok(Self { users, groups })
    }

    pub fn user(&self, name: &str) -> Option<&User> {
        self.users.iter().find(|user| same(&user.name, name))
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.iter().find(|group| same(&group.name, name))
    }

    /// Those that it is in.
    pub fn groups_of<'a>(&'a self, sid: &'a [u8]) -> impl Iterator<Item = &'a Group> {
        self.groups.iter().filter(move |group| group.has(sid))
    }

    pub fn is_administrator(&self, user: &User) -> bool {
        let sid = user.sid();
        let mut groups = self.groups_of(&sid);
        groups.any(|group| group.sid == access::ADMINISTRATORS)
    }
}

/// The identifier of an account or of a group of this computer.
pub fn sid_of(id: u32) -> Vec<u8> {
    let (start, _) = access::USER.split_at(access::USER.len() - 4);
    [start, &id.to_le_bytes()].concat()
}

/// The other way round.
pub fn id_of(sid: &[u8]) -> Option<u32> {
    let (start, _) = access::USER.split_at(access::USER.len() - 4);
    let id = sid.strip_prefix(start)?;
    Some(u32::from_le_bytes(id.try_into().ok()?))
}

/// Names do not distinguish case.
pub fn same(one: &str, other: &str) -> bool {
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    lower(one) == lower(other)
}

/// The variables of a program of a user, out of those of another one whose folder is `from`: they end
/// in a null each one, with one more at the end.
pub fn environment(
    own: Vec<(String, String)>,
    from: &str,
    user: &User,
    computer: &str,
) -> Vec<u16> {
    let without_drive = |path: &str| String::from(path.strip_prefix("C:").unwrap_or(path));
    let (from, to) = (without_drive(from), without_drive(&user.profile));
    let moved = own.into_iter().map(|(name, value)| {
        let value = match from.is_empty() {
            true => value,
            false => with_other_folder(&value, &from, &to),
        };
        (name, value)
    });
    let mut all: Vec<(String, String)> = moved.collect();
    let mut set = |name: &str, value: String| {
        all.retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        all.push((name.into(), value));
    };
    set("USERNAME", user.name.clone());
    set("USERDOMAIN", computer.into());
    // That of the system is for the user that windrost comes with. The others have their own.
    let temporary = match user.sid() == access::USER {
        true => String::from(r"C:\Temp"),
        false => alloc::format!(r"{}\AppData\Local\Temp", user.profile),
    };
    set("TEMP", temporary.clone());
    set("TMP", temporary);
    all.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block = Vec::new();
    for (name, value) in all {
        block.extend(alloc::format!("{name}={value}\0").encode_utf16());
    }
    block.push(0);
    block
}

/// Changes a folder for another one wherever it is a whole folder, without distinguishing case.
fn with_other_folder(text: &str, from: &str, to: &str) -> String {
    let (mut result, mut rest) = (String::new(), text);
    while let Some(next) = rest.chars().next() {
        let after = rest.get(from.len()..).unwrap_or_default();
        let start = rest.get(..from.len());
        let is_it = start.is_some_and(|start| start.eq_ignore_ascii_case(from))
            && after
                .chars()
                .next()
                .is_none_or(|next| "\\/;\"".contains(next));
        if is_it {
            result.push_str(to);
            rest = after;
        } else {
            result.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_of_another_user() {
        let pair = |(name, value): (&str, &str)| (String::from(name), String::from(value));
        let own = [
            (
                "PATH",
                r"C:\Windows;C:\Users\usuario\bin;C:\users\USUARIO;C:\Users\usuario2\x",
            ),
            ("USERPROFILE", r"C:\Users\usuario"),
            ("temp", r"C:\Temp"),
        ];
        let user = User {
            id: 1001,
            name: "ana".into(),
            profile: r"C:\Users\ana".into(),
            ..User::default()
        };
        let block = environment(own.map(pair).to_vec(), r"C:\Users\usuario", &user, "PC");
        let text = String::from_utf16(&block).unwrap();
        let all: Vec<&str> = text.split('\0').collect();
        let expected = [
            r"PATH=C:\Windows;C:\Users\ana\bin;C:\Users\ana;C:\Users\usuario2\x",
            r"TEMP=C:\Users\ana\AppData\Local\Temp",
            r"TMP=C:\Users\ana\AppData\Local\Temp",
            "USERDOMAIN=PC",
            "USERNAME=ana",
            r"USERPROFILE=C:\Users\ana",
            "",
            "",
        ];
        assert_eq!(all, expected);
    }
}
