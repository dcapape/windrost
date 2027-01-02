//! Who someone is, for the programs of the system that others ask for things.

use crate::line::function;
use comun::access::{self, Identity};
use comun::nt::integrity;

#[derive(Clone, PartialEq)]
pub struct Who {
    pub level: u32,
    /// Its identifier.
    pub user: Vec<u8>,
    /// Those of its groups, one after another.
    pub groups: Vec<u8>,
}

impl Who {
    /// The user that windrost comes with.
    pub fn usual(level: u32) -> Self {
        Self {
            level,
            user: access::USER.to_vec(),
            groups: access::USUAL_GROUPS.to_vec(),
        }
    }

    /// Someone who only belongs to the users, and is none of those that there are.
    pub fn anyone() -> Self {
        Self {
            level: integrity::MEDIUM,
            user: access::EVERYONE.to_vec(),
            groups: access::USERS.to_vec(),
        }
    }

    /// Of a program that is open. If it cannot be known, it is nobody in particular.
    pub fn of_process(process: usize, level: u32) -> Self {
        const LARGEST: usize = 4096;
        let mut data = vec![0; LARGEST];
        let size = function(c"kernel32.dll", c"MiosIdentityOf").map_or(0, |get| {
            // SAFETY: it is of that type, and what fits is stated.
            unsafe {
                let get: unsafe extern "system" fn(u64, *mut u8, u32) -> u32 =
                    std::mem::transmute(get);
                get(process as u64, data.as_mut_ptr(), LARGEST as u32)
            }
        });
        data.truncate(size as usize);
        match access::sid(&data) {
            Some(user) => Self {
                level,
                user: user.to_vec(),
                groups: data[user.len()..].to_vec(),
            },
            None => Self {
                level: level.min(integrity::LOW),
                ..Self::anyone()
            },
        }
    }

    pub fn identity(&self) -> Identity<'_> {
        Identity {
            level: self.level,
            user: &self.user,
            groups: &self.groups,
        }
    }

    pub fn is_usual(&self) -> bool {
        self.user == access::USER
    }

    /// Whose is what it creates: of the administrators if it acts as one.
    pub fn creator(&self) -> &[u8] {
        match self.level >= integrity::HIGH {
            true => access::ADMINISTRATORS,
            false => &self.user,
        }
    }
}

/// Whoever has signed in, or the one that windrost comes with while nobody has.
pub fn session_user() -> Vec<u8> {
    let own = crate::sign_in::session_sid();
    if own.is_empty() {
        access::USER.to_vec()
    } else {
        own
    }
}

/// Whether it is one of the accounts of this computer, and not one of those of the system or a group.
pub fn is_account(sid: &[u8]) -> bool {
    /// The number of the account.
    const LAST: usize = 4;
    sid.len() == access::USER.len() && sid.starts_with(&access::USER[..access::USER.len() - LAST])
}

/// An identifier as text.
pub fn sid_text(sid: &[u8]) -> String {
    let Some((&[version, _, a, b, c, d, e, f], parts)) = sid.split_first_chunk::<8>() else {
        return String::new();
    };
    let authority = u64::from_be_bytes([0, 0, a, b, c, d, e, f]);
    let start = format!("S-{version}-{authority}");
    parts.as_chunks::<4>().0.iter().fold(start, |text, part| {
        format!("{text}-{}", u32::from_le_bytes(*part))
    })
}
