//! The firewall as the window sees it, whether it is that of mi-os (`mios.rs`) or that of Windows
//! (`windows.rs`).

use crate::windows::Native;
use comun::firewall::Rule as KernelRule;
use std::net::IpAddr;

/// The error is for showing it.
pub type Result<T = ()> = std::result::Result<T, String>;

/// The protocols that have ports.
pub const TCP: u32 = 6;
pub const UDP: u32 = 17;

pub const ANY: &str = "Cualquiera";
pub const NEAR: &str = "Subred local";

/// Where a rule comes from, to find it again when changing it.
#[derive(Clone)]
pub enum Origin {
    New,
    MiOs(Box<KernelRule>),
    Windows(Native),
}

/// Two rules are the same if they say the same.
impl PartialEq for Origin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The ports and the addresses are in writing, because Windows admits words there.
#[derive(Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub is_enabled: bool,
    pub is_outbound: bool,
    pub blocks: bool,
    /// Empty if it is for all of them.
    pub program: String,
    pub protocol: u32,
    pub local_ports: String,
    pub remote_ports: String,
    pub remotes: String,
    /// The bits of the profiles in which it is applied. Zero in mi-os, which has none.
    pub profiles: u32,
    /// What else it asks for. Here it is only shown.
    pub extra: String,
    pub group: String,
    pub origin: Origin,
}

impl Rule {
    pub fn new(is_outbound: bool) -> Self {
        Self {
            name: String::new(),
            is_enabled: true,
            is_outbound,
            blocks: false,
            program: String::new(),
            protocol: TCP,
            local_ports: ANY.into(),
            remote_ports: ANY.into(),
            remotes: ANY.into(),
            profiles: 0,
            extra: String::new(),
            group: String::new(),
            origin: Origin::New,
        }
    }

    /// Does it have the same in everything that can be written here? The rest is put by the system.
    pub fn is_same(&self, other: &Self) -> bool {
        let choices = |one: &Self| {
            let action = (one.is_enabled, one.is_outbound, one.blocks);
            (action, one.protocol, one.profiles)
        };
        self.name == other.name
            && choices(self) == choices(other)
            && self.program == other.program
            && self.local_ports == other.local_ports
            && self.remote_ports == other.remote_ports
            && self.remotes == other.remotes
    }

    pub fn has_ports(protocol: u32) -> bool {
        matches!(protocol, TCP | UDP)
    }
}

/// What can be wrong in a rule.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Field {
    Name,
    Program,
    LocalPorts,
    RemotePorts,
    Remotes,
    Profiles,
}

/// What is done in each kind of network. mi-os has a single one.
#[derive(Clone, PartialEq)]
pub struct Profile {
    /// Empty if it is the only one.
    pub name: &'static str,
    /// Its bit in `Rule::profiles`.
    pub bit: u32,
    pub is_in_use: bool,
    pub is_on: bool,
    pub blocks_inbound: bool,
    pub blocks_outbound: bool,
    /// Also what the rules allow.
    pub blocks_everything: bool,
}

#[derive(Clone, Copy)]
pub enum Setting {
    IsOn,
    BlocksInbound,
    BlocksOutbound,
}

#[derive(Clone, PartialEq)]
pub struct Policy {
    pub profiles: Vec<Profile>,
    /// Something that whoever changes it should know.
    pub warning: &'static str,
}

impl Policy {
    pub fn blocks_outbound(&self) -> bool {
        let mut used = self.profiles.iter().filter(|one| one.is_in_use);
        used.any(|one| one.is_on && one.blocks_outbound)
    }
}

/// Something that has not been let through.
#[derive(Clone)]
pub struct Blocked {
    /// The last time, like those of files.
    pub when: u64,
    pub count: u32,
    pub is_outbound: bool,
    pub protocol: u32,
    pub local_port: u16,
    pub peer: IpAddr,
    pub peer_port: u16,
    /// Empty if it was for the system itself.
    pub program: String,
}

impl Blocked {
    /// Each attempt comes from another port, and is counted in the same one.
    pub fn is_same(&self, other: &Self) -> bool {
        let what = |one: &Self| {
            let port = match one.is_outbound {
                true => one.peer_port,
                false => one.local_port,
            };
            (one.is_outbound, one.protocol, port, one.peer)
        };
        what(self) == what(other) && self.program == other.program
    }
}

pub trait System {
    fn policy(&self) -> Result<Policy>;
    fn rules(&self) -> Result<Vec<Rule>>;
    /// The newest first.
    fn blocked(&self) -> Result<Vec<Blocked>>;
    /// Can this program change it? If not, it has to be opened as an administrator.
    fn can_change(&self) -> bool;
    /// And can it ask for that itself?
    fn can_elevate(&self) -> bool;
    /// Can the rules be read all the time without it being noticed?
    fn is_quick(&self) -> bool;
    /// How a typed rule is left, or what is wrong in it.
    fn check(&self, rule: &Rule) -> std::result::Result<Rule, (Field, String)>;
    fn set(&self, profile: u32, setting: Setting, value: bool) -> Result;
    fn add(&self, rule: &Rule) -> Result;
    /// Pairs of how they were and how they are left.
    fn replace(&self, changes: &[(Rule, Rule)]) -> Result;
    fn remove(&self, rules: &[Rule]) -> Result;
    fn reset(&self) -> Result;
}

/// That of the system on which it is running.
pub fn system() -> Result<Box<dyn System>> {
    match crate::windows::is_mios() {
        true => Ok(Box::new(crate::mios::MiOs)),
        false => Ok(Box::new(crate::windows::Windows::connect()?)),
    }
}
