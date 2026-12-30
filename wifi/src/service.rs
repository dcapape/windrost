//! What the programs ask the service (`wlansvc.exe`) through its pipe, and what it answers:
//! `wlanapi.dll` is on the other side. Each question goes in its own connection.

use crate::Mac;
use crate::profile::Security;
use alloc::string::String;
use alloc::vec::Vec;

pub const PIPE: &str = r"\\.\pipe\protectedprefix\mi-os\wlansvc";
/// The longest message, in either direction.
pub const LONGEST: usize = 256 * 1024;

/// What happens, with the numbers of Windows (`wlan_notification_acm_*`).
pub mod notice {
    pub const AUTOMATIC_ON: u32 = 1;
    pub const AUTOMATIC_OFF: u32 = 2;
    pub const SCAN_COMPLETE: u32 = 7;
    pub const CONNECTION_START: u32 = 9;
    pub const CONNECTION_COMPLETE: u32 = 10;
    pub const CONNECTION_FAILED: u32 = 11;
    pub const PROFILE_CHANGE: u32 = 15;
    pub const PROFILE_RENAMED: u32 = 16;
    pub const DISCONNECTED: u32 = 21;
    /// Of another list, that of the card (`wlan_notification_msm_radio_state_change`).
    pub const RADIO: u32 = 0x1_0007;
}

/// How the current connection was asked for (`WLAN_CONNECTION_MODE`).
pub mod mode {
    pub const PROFILE: u32 = 0;
    pub const TEMPORARY: u32 = 1;
    pub const AUTOMATIC: u32 = 4;
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Request {
    Status,
    /// All of them, in the order in which they are preferred, without what is secret (`Known`).
    Profiles,
    /// The XML of one, with its password as it is or protected.
    Profile {
        name: String,
        is_plain: bool,
    },
    SetProfile {
        xml: String,
        overwrites: bool,
    },
    DeleteProfile(String),
    RenameProfile {
        old: String,
        new: String,
    },
    SetPosition {
        name: String,
        position: u32,
    },
    /// Into the network of a profile: a saved one, or one that is only for this time.
    Connect {
        profile: String,
        is_temporary: bool,
        /// Only one of its access points.
        only: Option<Mac>,
    },
    Disconnect,
    /// Whether it comes into the networks that it knows on its own.
    SetAutomatic(bool),
    /// What has happened since the notice with that number. It waits a while if there is nothing.
    Notices(u64),
}

/// Of the current connection, or of the one that is being tried.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Status {
    pub is_automatic: bool,
    pub mode: u32,
    /// Empty if there is none.
    pub profile: String,
    /// The number of the last notice, to ask only for those that come after.
    pub last: u64,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Notice {
    pub code: u32,
    /// `WLAN_REASON_CODE_*`: zero if it has gone well.
    pub reason: u32,
    pub mode: u32,
    pub profile: String,
    pub network: Vec<u8>,
    pub is_secure: bool,
}

/// The one that a program is given: an error of Windows, or what it has asked for.
pub type Answer = Result<Vec<u8>, Refusal>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refusal {
    pub error: u32,
    /// `WLAN_REASON_CODE_*`, in a profile that is not valid.
    pub reason: u32,
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn number(&mut self, number: u32) -> &mut Self {
        self.0.extend(number.to_le_bytes());
        self
    }

    pub fn long(&mut self, number: u64) -> &mut Self {
        self.0.extend(number.to_le_bytes());
        self
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.number(bytes.len() as u32);
        self.0.extend(bytes);
        self
    }

    pub fn text(&mut self, text: &str) -> &mut Self {
        self.bytes(text.as_bytes())
    }
}

/// Reads what `Writer` has written. The other side may be any program: nothing is trusted.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn number(&mut self) -> Option<u32> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*number))
    }

    pub fn long(&mut self) -> Option<u64> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*number))
    }

    pub fn flag(&mut self) -> Option<bool> {
        self.number().map(|number| number != 0)
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let size = self.number()? as usize;
        let (bytes, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(bytes)
    }

    pub fn text(&mut self) -> Option<String> {
        core::str::from_utf8(self.bytes()?).ok().map(String::from)
    }
}

impl Request {
    pub fn write(&self) -> Vec<u8> {
        let mut out = Writer::default();
        match self {
            Self::Status => out.number(0),
            Self::Profiles => out.number(1),
            Self::Profile { name, is_plain } => out.number(2).text(name).number((*is_plain).into()),
            Self::SetProfile { xml, overwrites } => {
                out.number(3).text(xml).number((*overwrites).into())
            }
            Self::DeleteProfile(name) => out.number(4).text(name),
            Self::RenameProfile { old, new } => out.number(5).text(old).text(new),
            Self::SetPosition { name, position } => out.number(6).text(name).number(*position),
            Self::Connect {
                profile,
                is_temporary,
                only,
            } => {
                let only = only.as_ref().map_or(&[][..], |mac| mac);
                let out = out.number(7).text(profile);
                out.number((*is_temporary).into()).bytes(only)
            }
            Self::Disconnect => out.number(8),
            Self::SetAutomatic(is_on) => out.number(9).number((*is_on).into()),
            Self::Notices(after) => out.number(10).long(*after),
        };
        out.0
    }

    pub fn read(message: &[u8]) -> Option<Self> {
        let mut from = Reader(message);
        let request = match from.number()? {
            0 => Self::Status,
            1 => Self::Profiles,
            2 => Self::Profile {
                name: from.text()?,
                is_plain: from.flag()?,
            },
            3 => Self::SetProfile {
                xml: from.text()?,
                overwrites: from.flag()?,
            },
            4 => Self::DeleteProfile(from.text()?),
            5 => Self::RenameProfile {
                old: from.text()?,
                new: from.text()?,
            },
            6 => Self::SetPosition {
                name: from.text()?,
                position: from.number()?,
            },
            7 => Self::Connect {
                profile: from.text()?,
                is_temporary: from.flag()?,
                only: match from.bytes()? {
                    [] => None,
                    mac => Some(mac.try_into().ok()?),
                },
            },
            8 => Self::Disconnect,
            9 => Self::SetAutomatic(from.flag()?),
            10 => Self::Notices(from.long()?),
            _ => return None,
        };
        from.0.is_empty().then_some(request)
    }
}

pub fn write_answer(answer: &Answer) -> Vec<u8> {
    let mut out = Writer::default();
    match answer {
        Ok(body) => {
            out.number(0).number(0);
            out.0.extend(body);
        }
        Err(refusal) => {
            out.number(refusal.error).number(refusal.reason);
        }
    }
    out.0
}

/// `None` if it is not an answer of the service.
pub fn read_answer(message: &[u8]) -> Option<Answer> {
    let mut from = Reader(message);
    let (error, reason) = (from.number()?, from.number()?);
    Some(match error {
        0 => Ok(from.0.into()),
        error => Err(Refusal { error, reason }),
    })
}

impl Status {
    pub fn write(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.number(self.is_automatic.into()).number(self.mode);
        out.text(&self.profile).long(self.last);
        out.0
    }

    pub fn read(body: &[u8]) -> Option<Self> {
        let mut from = Reader(body);
        Some(Self {
            is_automatic: from.flag()?,
            mode: from.number()?,
            profile: from.text()?,
            last: from.long()?,
        })
    }
}

/// What is said of each profile without asking for it whole.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Known {
    pub name: String,
    pub network: Vec<u8>,
    pub security: Security,
    pub is_automatic: bool,
}

pub fn write_known<'a>(all: impl ExactSizeIterator<Item = &'a crate::profile::Profile>) -> Vec<u8> {
    let mut out = Writer::default();
    out.number(all.len() as u32);
    for one in all {
        let security = match one.security {
            Security::Open => 0,
            Security::Password => 1,
            Security::Sae {
                accepts_older: false,
            } => 2,
            Security::Sae {
                accepts_older: true,
            } => 3,
        };
        out.text(&one.name).bytes(&one.network);
        out.number(security).number(one.is_automatic.into());
    }
    out.0
}

fn read_one_known(from: &mut Reader) -> Option<Known> {
    Some(Known {
        name: from.text()?,
        network: from.bytes()?.into(),
        security: match from.number()? {
            0 => Security::Open,
            1 => Security::Password,
            number @ (2 | 3) => Security::Sae {
                accepts_older: number == 3,
            },
            _ => return None,
        },
        is_automatic: from.flag()?,
    })
}

pub fn read_known(body: &[u8]) -> Option<Vec<Known>> {
    let mut from = Reader(body);
    (0..from.number()?)
        .map(|_| read_one_known(&mut from))
        .collect()
}

/// The texts one after another.
pub fn write_names(names: &[String]) -> Vec<u8> {
    let mut out = Writer::default();
    out.number(names.len() as u32);
    names.iter().for_each(|name| _ = out.text(name));
    out.0
}

pub fn read_names(body: &[u8]) -> Option<Vec<String>> {
    let mut from = Reader(body);
    (0..from.number()?).map(|_| from.text()).collect()
}

/// The notices, and the number of the last one.
pub fn write_notices(last: u64, notices: &[Notice]) -> Vec<u8> {
    let mut out = Writer::default();
    out.long(last).number(notices.len() as u32);
    for one in notices {
        out.number(one.code).number(one.reason).number(one.mode);
        out.text(&one.profile).bytes(&one.network);
        out.number(one.is_secure.into());
    }
    out.0
}

pub fn read_notices(body: &[u8]) -> Option<(u64, Vec<Notice>)> {
    let mut from = Reader(body);
    let (last, count) = (from.long()?, from.number()?);
    let mut one = || {
        Some(Notice {
            code: from.number()?,
            reason: from.number()?,
            mode: from.number()?,
            profile: from.text()?,
            network: from.bytes()?.into(),
            is_secure: from.flag()?,
        })
    };
    let all: Option<Vec<Notice>> = (0..count).map(|_| one()).collect();
    Some((last, all?))
}
