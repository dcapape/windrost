//! The accounts and the groups of this computer, and what can be done with them. Here there is
//! nothing of Windows.

use crate::{
    Answer, FIRST, Group, Listed, MOST_COMMENT, MOST_NAME, MOST_PASSWORD, MOST_PATH, Parts, Reader,
    User, error, flag, id_of, same, sid_of,
};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access;

const MAGIC: &[u8; 8] = b"MIOSACC1";
const SALT: usize = 16;
const HASH: usize = 32;

/// What is kept of a password, from which it cannot be worked out.
#[derive(Clone, Debug, PartialEq)]
pub struct Secret {
    pub salt: [u8; SALT],
    pub hash: [u8; HASH],
}

impl Secret {
    pub fn new(password: &str, salt: [u8; SALT]) -> Answer<Self> {
        let hash = hash(password, &salt)?;
        Ok(Self { salt, hash })
    }

    pub fn is(&self, password: &str) -> bool {
        // How long it takes does not say where they differ.
        let differs = |other: [u8; HASH]| {
            let pairs = self.hash.iter().zip(other);
            pairs.fold(0, |all, (one, other)| all | one ^ other) != 0
        };
        hash(password, &self.salt).is_ok_and(|other| !differs(other))
    }
}

/// Argon2id, with 19 MiB and two turns: what OWASP recommends.
fn hash(password: &str, salt: &[u8; SALT]) -> Answer<[u8; HASH]> {
    const MEMORY_KIB: u32 = 19 << 10;
    const TURNS: u32 = 2;
    const LANES: u32 = 1;
    use argon2::{Algorithm, Argon2, Params, Version};
    let mut target = [0; HASH];
    let with = Params::new(MEMORY_KIB, TURNS, LANES, Some(HASH));
    let with = with.map_err(|_| error::INVALID_PARAMETER)?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, with)
        .hash_password_into(password.as_bytes(), salt, &mut target)
        .map_err(|_| error::INVALID_PARAMETER)?;
    Ok(target)
}

/// Without what Windows does not admit either, because of the paths and the commands where it goes.
fn check_name(name: &str, most: usize) -> Answer {
    const FORBIDDEN: &str = "\"/\\[]:;|=,+*?<>@%";
    let is_bad = |letter: char| letter.is_control() || FORBIDDEN.contains(letter);
    let is_empty = name.chars().all(|letter| letter == '.' || letter == ' ');
    let length = name.encode_utf16().count();
    // What the folder of the user would be called with it.
    let ends_badly = name.ends_with(['.', ' ']) || name.starts_with(' ');
    match is_empty || ends_badly || length > most || name.contains(is_bad) {
        true => Err(error::BAD_NAME),
        false => Ok(()),
    }
}

fn check_text(text: &str, most: usize) -> Answer {
    let is_bad = text.contains('\0') || text.encode_utf16().count() > most;
    match is_bad {
        true => Err(error::INVALID_PARAMETER),
        false => Ok(()),
    }
}

pub fn check_password(password: &str) -> Answer {
    match password.encode_utf16().count() > MOST_PASSWORD || password.contains('\0') {
        true => Err(error::PASSWORD_TOO_LONG),
        false => Ok(()),
    }
}

/// Everything there is.
#[derive(Clone, Debug, PartialEq)]
pub struct Accounts {
    /// The next number that is given.
    next: u32,
    all: Listed,
    /// By the number of its user. Whoever is not here has none, and can only sign in at the computer
    /// itself.
    passwords: BTreeMap<u32, Secret>,
}

impl Default for Accounts {
    /// What a windrost where nobody has touched anything has.
    fn default() -> Self {
        Self {
            next: FIRST + 1,
            passwords: BTreeMap::new(),
            all: Listed::usual(),
        }
    }
}

impl Accounts {
    // --- In the disk ---

    pub fn write(&self) -> Vec<u8> {
        let parts = self.all.put(Parts::default().number(self.next));
        let parts = parts.number(self.passwords.len() as u64);
        let parts = self.passwords.iter().fold(parts, |parts, (id, one)| {
            parts.number(*id).put(&one.salt).put(&one.hash)
        });
        [&MAGIC[..], &sum(&parts.0).to_le_bytes(), &parts.0].concat()
    }

    /// Fails if it is not whole: it is better not to let anyone in than to let in whoever should not.
    pub fn read(data: &[u8]) -> Answer<Self> {
        const INVALID: u32 = error::INVALID_DATA;
        let data = data.strip_prefix(MAGIC).ok_or(INVALID)?;
        let (given, data) = data.split_first_chunk().ok_or(INVALID)?;
        if u64::from_le_bytes(*given) != sum(data) {
            return Err(INVALID);
        }
        let mut reader = Reader(data);
        let next = reader.small()?;
        let all = Listed::take(&mut reader)?;
        let mut passwords = BTreeMap::new();
        for _ in 0..reader.number()? {
            let id = reader.small()?;
            let salt = reader.take()?.try_into().map_err(|_| INVALID)?;
            let hash = reader.take()?.try_into().map_err(|_| INVALID)?;
            passwords.insert(id, Secret { salt, hash });
        }
        let new = Self {
            next,
            all,
            passwords,
        };
        let is_known = new.all.users.iter().all(|user| user.id < next);
        match is_known && new.has_administrator() && reader.0.is_empty() {
            true => Ok(new),
            false => Err(INVALID),
        }
    }

    /// What anyone can know: everything but the passwords, of which only whether there is one is
    /// said, in `flag::NO_PASSWORD`.
    pub fn list(&self) -> Listed {
        let mut all = self.all.clone();
        for user in &mut all.users {
            if !self.passwords.contains_key(&user.id) {
                user.flags |= flag::NO_PASSWORD;
            }
        }
        all
    }

    // --- Looking for something ---

    pub fn user(&self, name: &str) -> Answer<&User> {
        self.all.user(name).ok_or(error::NO_SUCH_USER)
    }

    pub fn password(&self, id: u32) -> Option<&Secret> {
        self.passwords.get(&id)
    }

    fn user_mut(&mut self, name: &str) -> Answer<&mut User> {
        let mut users = self.all.users.iter_mut();
        let found = users.find(|user| same(&user.name, name));
        found.ok_or(error::NO_SUCH_USER)
    }

    fn by_id(&mut self, id: u32) -> Option<&mut User> {
        self.all.users.iter_mut().find(|user| user.id == id)
    }

    fn group_mut(&mut self, name: &str) -> Answer<&mut Group> {
        let mut groups = self.all.groups.iter_mut();
        let found = groups.find(|group| same(&group.name, name));
        found.ok_or(error::NO_SUCH_GROUP)
    }

    /// Those that an account is in, one after another, as the kernel wants them.
    pub fn groups_of(&self, sid: &[u8]) -> Vec<u8> {
        let groups = self.all.groups_of(sid);
        groups.flat_map(|group| group.sid.clone()).collect()
    }

    /// Someone has to be able to repair the rest.
    fn has_administrator(&self) -> bool {
        let mut users = self.all.users.iter();
        users.any(|user| user.is_active() && self.all.is_administrator(user))
    }

    /// Whoever goes in without being asked anything: the only one that can, if it has no password.
    pub fn only_one(&self) -> Option<&User> {
        let mut active = self.all.users.iter().filter(|user| user.is_active());
        let first = active.next()?;
        let is_open =
            !self.passwords.contains_key(&first.id) && first.flags & flag::MUST_CHANGE == 0;
        (active.next().is_none() && is_open).then_some(first)
    }

    // --- Changing it ---

    /// Does something, and if it fails or nobody is left to repair it, nothing has happened.
    fn change(&mut self, act: impl FnOnce(&mut Self) -> Answer) -> Answer {
        let mut new = self.clone();
        act(&mut new)?;
        if !new.has_administrator() {
            return Err(error::LAST_ADMINISTRATOR);
        }
        *self = new;
        Ok(())
    }

    /// The names of users and groups, and those that Windows knows, do not repeat.
    fn check_free(&self, name: &str, own: &[u8]) -> Answer {
        if access::NAMES.iter().any(|known| same(known, name)) {
            let mut groups = self.all.groups.iter();
            let is_own = groups.any(|group| group.sid == own && same(&group.name, name));
            return match is_own {
                true => Ok(()),
                false => Err(error::GROUP_EXISTS),
            };
        }
        let mut users = self.all.users.iter();
        if users.any(|user| same(&user.name, name) && user.sid() != own) {
            return Err(error::USER_EXISTS);
        }
        let mut groups = self.all.groups.iter();
        match groups.any(|group| same(&group.name, name) && group.sid != own) {
            true => Err(error::GROUP_EXISTS),
            false => Ok(()),
        }
    }

    fn check_user(&self, user: &User) -> Answer {
        check_name(&user.name, MOST_NAME)?;
        self.check_free(&user.name, &user.sid())?;
        check_text(&user.full_name, MOST_COMMENT)?;
        check_text(&user.comment, MOST_COMMENT)?;
        check_text(&user.script, MOST_PATH)?;
        check_text(&user.home, MOST_PATH)?;
        // Whoever had to change it and could not would never come in again.
        const STUCK: u32 = flag::MUST_CHANGE | flag::CANNOT_CHANGE;
        match user.flags & !flag::ALL == 0 && user.flags & STUCK != STUCK {
            true => Ok(()),
            false => Err(error::INVALID_PARAMETER),
        }
    }

    fn take_id(&mut self) -> Answer<u32> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or(error::INVALID_PARAMETER)?;
        Ok(id)
    }

    /// The number, the folder and the dates of `new` do not count. As in Windows, it is in no group.
    pub fn add_user(&mut self, new: User, secret: Option<Secret>, now: u64) -> Answer {
        self.change(|own| {
            let user = User {
                id: own.take_id()?,
                profile: String::new(),
                last_logon: 0,
                password_set: now,
                ..new
            };
            own.check_user(&user)?;
            if let Some(secret) = secret {
                own.passwords.insert(user.id, secret);
            }
            own.all.users.push(user);
            Ok(())
        })
    }

    /// The name, the texts and the options. The rest stays as it was.
    pub fn set_user(&mut self, name: &str, new: User) -> Answer {
        self.change(|own| {
            let old = own.user(name)?;
            let user = User {
                id: old.id,
                profile: old.profile.clone(),
                last_logon: old.last_logon,
                password_set: old.password_set,
                ..new
            };
            own.check_user(&user)?;
            *own.user_mut(name)? = user;
            Ok(())
        })
    }

    /// `None` leaves it without one.
    pub fn set_password(&mut self, name: &str, secret: Option<Secret>, now: u64) -> Answer {
        let user = self.user_mut(name)?;
        user.password_set = now;
        user.flags &= !flag::MUST_CHANGE;
        let id = user.id;
        match secret {
            Some(secret) => self.passwords.insert(id, secret),
            None => self.passwords.remove(&id),
        };
        Ok(())
    }

    /// The one that windrost comes with cannot be deleted, as `Administrator` in Windows, but it can
    /// be disabled: programs and folders of the system count on it.
    pub fn delete_user(&mut self, name: &str) -> Answer {
        self.change(|own| {
            let (id, sid) = {
                let user = own.user(name)?;
                (user.id, user.sid())
            };
            if id == FIRST {
                return Err(error::SPECIAL_ACCOUNT);
            }
            own.all.users.retain(|user| user.id != id);
            own.passwords.remove(&id);
            for group in &mut own.all.groups {
                group.members.retain(|member| *member != sid);
            }
            Ok(())
        })
    }

    pub fn add_group(&mut self, name: &str, comment: &str) -> Answer {
        self.change(|own| {
            check_name(name, MOST_COMMENT)?;
            check_text(comment, MOST_COMMENT)?;
            own.check_free(name, &[])?;
            let sid = sid_of(own.take_id()?);
            own.all.groups.push(Group {
                sid,
                name: name.into(),
                comment: comment.into(),
                members: Vec::new(),
            });
            Ok(())
        })
    }

    pub fn set_group(&mut self, name: &str, new: &str, comment: &str) -> Answer {
        self.change(|own| {
            let sid = own.group_mut(name)?.sid.clone();
            check_name(new, MOST_COMMENT)?;
            check_text(comment, MOST_COMMENT)?;
            // Programs look for those of Windows by their name.
            if id_of(&sid).is_none() && !same(name, new) {
                return Err(error::SPECIAL_ACCOUNT);
            }
            own.check_free(new, &sid)?;
            let group = own.group_mut(name)?;
            group.name = new.into();
            group.comment = comment.into();
            Ok(())
        })
    }

    /// Those of Windows stay.
    pub fn delete_group(&mut self, name: &str) -> Answer {
        self.change(|own| {
            let sid = own.group_mut(name)?.sid.clone();
            if id_of(&sid).is_none() {
                return Err(error::SPECIAL_ACCOUNT);
            }
            own.all.groups.retain(|group| group.sid != sid);
            Ok(())
        })
    }

    /// Only the accounts of this computer: groups do not go inside others.
    pub fn add_member(&mut self, name: &str, sid: &[u8]) -> Answer {
        self.change(|own| {
            let id = id_of(sid).ok_or(error::NO_SUCH_MEMBER)?;
            own.by_id(id).ok_or(error::NO_SUCH_MEMBER)?;
            let group = own.group_mut(name)?;
            if group.has(sid) {
                return Err(error::IS_A_MEMBER);
            }
            group.members.push(sid.to_vec());
            Ok(())
        })
    }

    pub fn delete_member(&mut self, name: &str, sid: &[u8]) -> Answer {
        self.change(|own| {
            let group = own.group_mut(name)?;
            let before = group.members.len();
            group.members.retain(|member| member != sid);
            match group.members.len() == before {
                true => Err(error::NOT_A_MEMBER),
                false => Ok(()),
            }
        })
    }

    /// Since it has its folder, it does not change, even if the name does.
    pub fn set_profile(&mut self, id: u32, path: &str) {
        if let Some(user) = self.by_id(id) {
            user.profile = path.into();
        }
    }

    pub fn signed_in(&mut self, id: u32, now: u64) {
        if let Some(user) = self.by_id(id) {
            user.last_logon = now;
        }
    }
}

/// FNV-1a. It is against what breaks, and not against anyone: nobody else can write the file.
pub(crate) fn sum(data: &[u8]) -> u64 {
    data.iter().fold(0xCBF2_9CE4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> User {
        User {
            name: name.into(),
            ..User::default()
        }
    }

    fn secret(password: &str) -> Secret {
        Secret::new(password, [7; SALT]).unwrap()
    }

    /// With one more, who is a standard user.
    fn two() -> Accounts {
        let mut all = Accounts::default();
        all.add_user(named("ana"), Some(secret("uno")), 5).unwrap();
        all.add_member("Users", &sid_of(1001)).unwrap();
        all
    }

    #[test]
    fn what_it_starts_with() {
        let all = Accounts::default();
        let user = all.user("USUARIO").unwrap();
        assert_eq!(user.sid(), access::USER);
        assert_eq!(all.groups_of(access::USER), access::USUAL_GROUPS);
        assert_eq!(all.only_one(), Some(user));
        assert!(all.list().users[0].flags & flag::NO_PASSWORD != 0);
    }

    #[test]
    fn passwords() {
        let all = two();
        let kept = all.password(1001).unwrap();
        assert!(kept.is("uno") && !kept.is("Uno") && !kept.is(""));
        // With another salt it is another one.
        assert_ne!(Secret::new("uno", [8; SALT]).unwrap().hash, kept.hash);
        assert_eq!(
            check_password(&"a".repeat(128)),
            Err(error::PASSWORD_TOO_LONG)
        );
        assert!(all.list().users[1].flags & flag::NO_PASSWORD == 0);
        // There are two: somebody has to choose.
        assert_eq!(all.only_one(), None);
    }

    #[test]
    fn whoever_has_to_change_it_is_asked() {
        let mut all = Accounts::default();
        let mut user = all.user("usuario").unwrap().clone();
        user.flags |= flag::MUST_CHANGE;
        all.set_user("usuario", user).unwrap();
        assert_eq!(all.only_one(), None);
        all.set_password("usuario", None, 9).unwrap();
        assert!(all.only_one().is_some());
        all.set_password("usuario", Some(secret("x")), 9).unwrap();
        assert_eq!(all.only_one(), None);
    }

    #[test]
    fn names() {
        let mut all = two();
        let mut add = |name: &str| all.add_user(named(name), None, 0);
        for bad in [
            "",
            " ",
            "..",
            "a/b",
            "a\\b",
            "a.",
            "a@b",
            "a\nb",
            &"a".repeat(21),
        ] {
            assert_eq!(add(bad), Err(error::BAD_NAME), "{bad:?}");
        }
        assert_eq!(add("ANA"), Err(error::USER_EXISTS));
        assert_eq!(add("users"), Err(error::GROUP_EXISTS));
        assert_eq!(add("System"), Err(error::GROUP_EXISTS));
        assert_eq!(add("Ñandú"), Ok(()));
        assert_eq!(add("ñANDÚ"), Err(error::USER_EXISTS));
        assert_eq!(all.add_group("ana", ""), Err(error::USER_EXISTS));
        // Its own name, with other case, is free.
        all.set_user("ana", named("Ana")).unwrap();
        assert_eq!(all.user("ana").unwrap().name, "Ana");
    }

    #[test]
    fn numbers_are_not_given_again() {
        let mut all = two();
        all.delete_user("ana").unwrap();
        assert!(all.groups_of(&sid_of(1001)).is_empty() && all.password(1001).is_none());
        all.add_user(named("ana"), None, 0).unwrap();
        assert_eq!(all.user("ana").unwrap().id, 1002);
        // Neither those of what has failed in the middle count as given.
        assert!(all.add_user(named("ana"), None, 0).is_err());
        all.add_group("otros", "").unwrap();
        assert_eq!(all.list().group("otros").unwrap().sid, sid_of(1003));
    }

    #[test]
    fn there_is_always_an_administrator() {
        const LAST: Answer = Err(error::LAST_ADMINISTRATOR);
        let mut all = two();
        let before = all.clone();
        let mut off = all.user("usuario").unwrap().clone();
        off.flags |= flag::DISABLED;
        assert_eq!(all.set_user("usuario", off.clone()), LAST);
        assert_eq!(all.delete_member("Administrators", access::USER), LAST);
        assert_eq!(all.delete_user("usuario"), Err(error::SPECIAL_ACCOUNT));
        assert_eq!(all, before);
        all.add_member("administrators", &sid_of(1001)).unwrap();
        all.set_user("usuario", off).unwrap();
        assert_eq!(all.delete_user("ana"), LAST);
    }

    #[test]
    fn groups() {
        let mut all = two();
        assert_eq!(all.delete_group("Users"), Err(error::SPECIAL_ACCOUNT));
        let renamed = all.set_group("Users", "Gente", "");
        assert_eq!(renamed, Err(error::SPECIAL_ACCOUNT));
        all.set_group("Users", "Users", "otro texto").unwrap();
        all.add_group("casa", "los de casa").unwrap();
        let ana = sid_of(1001);
        assert_eq!(
            all.add_member("casa", &sid_of(1050)),
            Err(error::NO_SUCH_MEMBER)
        );
        assert_eq!(
            all.add_member("casa", access::USERS),
            Err(error::NO_SUCH_MEMBER)
        );
        all.add_member("casa", &ana).unwrap();
        assert_eq!(all.add_member("casa", &ana), Err(error::IS_A_MEMBER));
        all.set_group("casa", "hogar", "").unwrap();
        assert_eq!(all.groups_of(&ana), [access::USERS, &sid_of(1002)].concat());
        all.delete_member("hogar", &ana).unwrap();
        assert_eq!(all.delete_member("hogar", &ana), Err(error::NOT_A_MEMBER));
        all.delete_group("hogar").unwrap();
        assert_eq!(all.delete_group("hogar"), Err(error::NO_SUCH_GROUP));
    }

    #[test]
    fn what_is_written_is_read_and_what_is_damaged_is_not() {
        let mut all = two();
        all.add_group("casa", "los de casa").unwrap();
        all.set_profile(1001, r"C:\Users\ana");
        all.signed_in(1001, 77);
        let data = all.write();
        assert_eq!(Accounts::read(&data), Ok(all));
        for size in 0..data.len() {
            assert!(Accounts::read(&data[..size]).is_err());
        }
        for at in 0..data.len() {
            let mut wrong = data.clone();
            wrong[at] ^= 0x10;
            assert!(Accounts::read(&wrong).is_err());
        }
        assert!(Accounts::read(&[&data[..], &[0]].concat()).is_err());
    }
}
