//! The local policy: which rights each account and group has, what passwords have to be like, and the
//! secrets that the programs of the system leave here. Here there is nothing of Windows.

use crate::{Answer, Parts, Reader, Rules, error, same};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use comun::{access, privilege};

const MAGIC: &[u8; 8] = b"MIOSPOL1";

/// The rights to sign in, after the privileges. Their names are those that Microsoft documents.
const LOGON_RIGHTS: [&str; 10] = [
    "SeInteractiveLogonRight",
    "SeNetworkLogonRight",
    "SeBatchLogonRight",
    "SeServiceLogonRight",
    "SeRemoteInteractiveLogonRight",
    "SeDenyInteractiveLogonRight",
    "SeDenyNetworkLogonRight",
    "SeDenyBatchLogonRight",
    "SeDenyServiceLogonRight",
    "SeDenyRemoteInteractiveLogonRight",
];
/// The bit of the first one. Those before are the privileges, with their numbers.
const FIRST_RIGHT: u32 = 48;
/// From a right to the one that denies it.
const DENIES: u32 = 5;
const PRIVILEGES: u64 = (1 << FIRST_RIGHT) - 1;

const INTERACTIVE: u32 = FIRST_RIGHT;
const NETWORK: u32 = FIRST_RIGHT + 1;
const BATCH: u32 = FIRST_RIGHT + 2;
const SERVICE: u32 = FIRST_RIGHT + 3;
const REMOTE: u32 = FIRST_RIGHT + 4;

/// The bit of a right, by its name.
pub fn right(name: &str) -> Option<u32> {
    let mut names = LOGON_RIGHTS.iter();
    let of_logon = names.position(|one| one.eq_ignore_ascii_case(name));
    let of_logon = of_logon.map(|at| at as u32 + FIRST_RIGHT);
    of_logon.or_else(|| privilege::number(name))
}

pub fn names(rights: u64) -> impl Iterator<Item = String> {
    let bits = (0..u64::BITS).filter(move |bit| rights >> bit & 1 != 0);
    bits.filter_map(|bit| match bit.checked_sub(FIRST_RIGHT) {
        Some(at) => LOGON_RIGHTS
            .get(at as usize)
            .map(|name| String::from(*name)),
        None => privilege::name(bit).map(|(name, _)| alloc::format!("Se{name}Privilege")),
    })
}

/// `S-1-5-32-551` and the like.
const fn of_computer(number: u16) -> [u8; 16] {
    let [low, high] = number.to_le_bytes();
    [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, low, high, 0, 0]
}

const BACKUP_OPERATORS: [u8; 16] = of_computer(551);
const REMOTE_USERS: [u8; 16] = of_computer(555);
const PERFORMANCE_USERS: [u8; 16] = of_computer(559);
/// `NT SERVICE\ALL SERVICES`
const ALL_SERVICES: [u8; 16] = [1, 2, 0, 0, 0, 0, 0, 5, 80, 0, 0, 0, 0, 0, 0, 0];

/// What a program left to be kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub data: Vec<u8>,
    /// The one before, which is still there in case the new one was not good.
    pub old: Option<Vec<u8>>,
    /// In units of 100 nanoseconds since 1601.
    pub when: u64,
    pub old_when: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    /// A bit for each right.
    rights: BTreeMap<Vec<u8>, u64>,
    pub rules: Rules,
    secrets: BTreeMap<String, Kept>,
}

impl Default for Policy {
    /// What Microsoft documents for a Windows that is in no domain.
    fn default() -> Self {
        let bits = |list: &[u32]| list.iter().fold(0, |all, bit| all | 1 << bit);
        use comun::nt::integrity::{HIGH, MEDIUM};
        let user = privilege::of_level(MEDIUM) | bits(&[INTERACTIVE, NETWORK]);
        let all = [
            (
                access::EVERYONE.to_vec(),
                bits(&[NETWORK, privilege::CHANGE_NOTIFY]),
            ),
            (access::USERS.to_vec(), user),
            (
                access::ADMINISTRATORS.to_vec(),
                privilege::of_level(HIGH) | bits(&[INTERACTIVE, NETWORK, BATCH, REMOTE]),
            ),
            (
                BACKUP_OPERATORS.to_vec(),
                bits(&[
                    INTERACTIVE,
                    NETWORK,
                    BATCH,
                    privilege::BACKUP,
                    privilege::RESTORE,
                    privilege::SHUTDOWN,
                    privilege::CHANGE_NOTIFY,
                ]),
            ),
            (PERFORMANCE_USERS.to_vec(), bits(&[BATCH])),
            (REMOTE_USERS.to_vec(), bits(&[REMOTE])),
            (ALL_SERVICES.to_vec(), bits(&[SERVICE])),
        ];
        Self {
            rights: BTreeMap::from(all),
            rules: Rules::default(),
            secrets: BTreeMap::new(),
        }
    }
}

/// How long the name and the data of a secret can be, as in Windows.
const LONGEST_NAME: usize = 128;
const LONGEST_SECRET: usize = 65536;

impl Policy {
    // --- Rights ---

    /// Those that were given to that account or group itself.
    pub fn own(&self, sid: &[u8]) -> Option<u64> {
        self.rights.get(sid).copied()
    }

    pub fn add(&mut self, sid: &[u8], rights: u64) {
        *self.rights.entry(sid.to_vec()).or_default() |= rights;
    }

    /// Without rights, it is no longer here.
    pub fn remove(&mut self, sid: &[u8], rights: u64) -> Answer {
        let own = self.rights.get_mut(sid).ok_or(error::NO_SUCH_MEMBER)?;
        *own &= !rights;
        if *own == 0 {
            self.rights.remove(sid);
        }
        Ok(())
    }

    /// Who has one, or anything if none is said.
    pub fn with(&self, right: Option<u32>) -> impl Iterator<Item = &[u8]> {
        let has = move |rights: u64| right.is_none_or(|bit| rights >> bit & 1 != 0);
        let all = self.rights.iter().filter(move |(_, rights)| has(**rights));
        all.map(|(sid, _)| &sid[..])
    }

    /// Those of somebody, with all of its groups, one after another.
    fn all_of(&self, sid: &[u8], groups: &[u8]) -> u64 {
        let groups = access::Sids(groups).chain([sid, access::EVERYONE]);
        groups.fold(0, |all, one| all | self.own(one).unwrap_or(0))
    }

    /// The privileges that its credentials have.
    pub fn privileges(&self, sid: &[u8], groups: &[u8]) -> u64 {
        self.all_of(sid, groups) & PRIVILEGES
    }

    /// Whether it can sign in that way: one of those of `LogonUser`.
    pub fn may_sign_in(&self, sid: &[u8], groups: &[u8], kind: u32) -> Answer {
        let right = match kind {
            // At the computer itself, unlocking it, with what was kept, or only for the network
            // from here.
            2 | 7 | 9 | 11 | 13 => INTERACTIVE,
            3 | 8 => NETWORK,
            4 => BATCH,
            5 => SERVICE,
            10 | 12 => REMOTE,
            _ => return Err(error::INVALID_PARAMETER),
        };
        let rights = self.all_of(sid, groups);
        match rights >> right & 1 != 0 && rights >> (right + DENIES) & 1 == 0 {
            true => Ok(()),
            false => Err(error::KIND_NOT_GRANTED),
        }
    }

    // --- Secrets ---

    pub fn secret(&self, name: &str) -> Option<&Kept> {
        let mut all = self.secrets.iter();
        all.find(|(known, _)| same(known, name)).map(|(_, one)| one)
    }

    /// Without data, it is forgotten.
    pub fn set_secret(&mut self, name: &str, data: Option<Vec<u8>>, now: u64) -> Answer {
        if name.is_empty() || name.contains(['\0', '\\']) || name.len() > LONGEST_NAME {
            return Err(error::INVALID_PARAMETER);
        }
        let known = self.secrets.keys().find(|known| same(known, name)).cloned();
        let Some(data) = data else {
            let known = known.ok_or(error::FILE_NOT_FOUND)?;
            self.secrets.remove(&known);
            return Ok(());
        };
        if data.len() > LONGEST_SECRET {
            return Err(error::INVALID_PARAMETER);
        }
        let one = self.secrets.entry(known.unwrap_or_else(|| name.into()));
        match one {
            alloc::collections::btree_map::Entry::Vacant(place) => {
                place.insert(Kept {
                    data,
                    when: now,
                    ..Kept::default()
                });
            }
            alloc::collections::btree_map::Entry::Occupied(mut place) => {
                let one = place.get_mut();
                one.old = Some(core::mem::replace(&mut one.data, data));
                one.old_when = core::mem::replace(&mut one.when, now);
            }
        }
        Ok(())
    }

    // --- In the disk ---

    pub fn write(&self) -> Vec<u8> {
        let parts = self.rules.put(Parts::default());
        let parts = parts.number(self.rights.len() as u64);
        let parts = self
            .rights
            .iter()
            .fold(parts, |parts, (sid, rights)| parts.put(sid).number(*rights));
        let parts = parts.number(self.secrets.len() as u64);
        let parts = self.secrets.iter().fold(parts, |parts, (name, one)| {
            let parts = parts.text(name).put(&one.data).number(one.when);
            let parts = parts.number(one.old.is_some() as u64);
            let old = one.old.as_deref().unwrap_or_default();
            parts.put(old).number(one.old_when)
        });
        [
            &MAGIC[..],
            &crate::model::sum(&parts.0).to_le_bytes(),
            &parts.0,
        ]
        .concat()
    }

    /// Fails if it is not whole.
    pub fn read(data: &[u8]) -> Answer<Self> {
        const INVALID: u32 = error::INVALID_DATA;
        let data = data.strip_prefix(MAGIC).ok_or(INVALID)?;
        let (given, data) = data.split_first_chunk().ok_or(INVALID)?;
        if u64::from_le_bytes(*given) != crate::model::sum(data) {
            return Err(INVALID);
        }
        let mut reader = Reader(data);
        let rules = Rules::take(&mut reader)?;
        let mut rights = BTreeMap::new();
        for _ in 0..reader.number()? {
            let sid = reader.take()?;
            if access::sid(sid) != Some(sid) {
                return Err(INVALID);
            }
            rights.insert(sid.to_vec(), reader.number()?);
        }
        let mut secrets = BTreeMap::new();
        for _ in 0..reader.number()? {
            let name = reader.text()?;
            let (data, when) = (reader.take()?.to_vec(), reader.number()?);
            let has_old = reader.number()? != 0;
            let (old, old_when) = (reader.take()?.to_vec(), reader.number()?);
            secrets.insert(
                name,
                Kept {
                    data,
                    when,
                    old: has_old.then_some(old),
                    old_when,
                },
            );
        }
        match reader.0.is_empty() {
            true => Ok(Self {
                rights,
                rules,
                secrets,
            }),
            false => Err(INVALID),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &[u8] = &[
        1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE9, 3, 0, 0,
    ];

    #[test]
    fn names_of_rights() {
        for name in ["SeDebugPrivilege", "SeServiceLogonRight", "SeTcbPrivilege"] {
            let bit = right(name).unwrap();
            assert_eq!(names(1 << bit).collect::<Vec<_>>(), [name]);
        }
        assert_eq!(right("sedenyserviceLOGONright"), Some(SERVICE + DENIES));
        assert_eq!(right("SeNothingPrivilege"), None);
    }

    #[test]
    fn who_can_sign_in() {
        let mut policy = Policy::default();
        let (here, batch, service) = (2, 4, 5);
        let may = |policy: &Policy, groups: &[u8], kind| policy.may_sign_in(ANA, groups, kind);
        assert!(may(&policy, access::USERS, here).is_ok());
        assert!(may(&policy, &[], here).is_err());
        assert!(may(&policy, access::USERS, batch).is_err());
        assert!(may(&policy, access::ADMINISTRATORS, batch).is_ok());
        assert!(may(&policy, access::ADMINISTRATORS, service).is_err());
        policy.add(ANA, 1 << SERVICE);
        assert!(may(&policy, &[], service).is_ok());
        // To deny it counts more than to grant it.
        policy.add(ANA, 1 << (SERVICE + DENIES) | 1 << (INTERACTIVE + DENIES));
        assert!(may(&policy, access::USERS, service).is_err());
        assert!(may(&policy, access::USERS, here).is_err());
        policy.remove(ANA, u64::MAX).unwrap();
        assert!(may(&policy, access::USERS, here).is_ok());
        assert_eq!(policy.own(ANA), None);
        assert!(policy.remove(ANA, 1).is_err());
        assert_eq!(
            may(&policy, access::USERS, 99),
            Err(error::INVALID_PARAMETER)
        );
    }

    #[test]
    fn privileges_of_everybody() {
        let mut policy = Policy::default();
        let has = |policy: &Policy, groups: &[u8], bit: u32| {
            policy.privileges(ANA, groups) >> bit & 1 != 0
        };
        assert!(has(&policy, &[], privilege::CHANGE_NOTIFY));
        assert!(!has(&policy, access::USERS, privilege::DEBUG));
        assert!(has(&policy, access::ADMINISTRATORS, privilege::DEBUG));
        policy.add(ANA, 1 << privilege::LOCK_MEMORY | 1 << BATCH);
        assert!(has(&policy, &[], privilege::LOCK_MEMORY));
        assert_eq!(policy.privileges(ANA, access::USERS) & !PRIVILEGES, 0);
        let all: Vec<_> = policy.with(right("SeBatchLogonRight")).collect();
        assert!(all.contains(&ANA) && all.contains(&access::ADMINISTRATORS));
        assert!(!all.contains(&access::USERS));
    }

    #[test]
    fn secrets_and_the_disk() {
        let mut policy = Policy::default();
        policy
            .set_secret("L$one", Some(b"first".to_vec()), 5)
            .unwrap();
        policy
            .set_secret("l$ONE", Some(b"second".to_vec()), 9)
            .unwrap();
        let one = policy.secret("L$One").unwrap();
        assert_eq!(
            (&one.data[..], one.when, one.old_when),
            (&b"second"[..], 9, 5)
        );
        assert_eq!(one.old.as_deref(), Some(&b"first"[..]));
        policy.rules.minimum_length = 8;
        policy.add(ANA, 1 << SERVICE);
        let data = policy.write();
        assert_eq!(Policy::read(&data), Ok(policy.clone()));
        assert!(Policy::read(&data[..data.len() - 1]).is_err());
        let mut bad = data.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(Policy::read(&bad).is_err());
        policy.set_secret("L$one", None, 0).unwrap();
        assert!(policy.secret("L$one").is_none());
        assert!(policy.set_secret("L$one", None, 0).is_err());
        assert!(policy.set_secret("", Some(Vec::new()), 0).is_err());
    }
}
