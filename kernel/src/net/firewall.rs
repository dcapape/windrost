//! The firewall: nobody from outside starts talking to a program unless there is a rule for it. What
//! a program starts, and the answers to it, need none. It is on unless someone turns it off, and
//! what is chosen is kept on disk.

use super::{Entry, Result, STACK};
use crate::kept;
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{FirewallRule, FirewallState, Status, firewall};
use core::net::{IpAddr, SocketAddr};

const NAME: &str = "cortafuegos";
/// The first number of the file.
const VERSION: u32 = 1;
const MOST_RULES: usize = 256;
const RULE_WORDS: usize = size_of::<FirewallRule>() / 4;

/// How long the answer to a datagram is waited for.
const ANSWER_TIME: u64 = 120 * TICKS_PER_SECOND;
/// The same if it was for everyone, because then anyone can answer.
const GROUP_ANSWER_TIME: u64 = 3 * TICKS_PER_SECOND;
/// To how many different places a socket can be waiting for an answer from.
const MOST_ASKED: usize = 64;

struct Rule {
    /// As it was given.
    given: FirewallRule,
    /// In lowercase. Empty if it is for all of them.
    program: String,
}

pub struct Firewall {
    pub is_on: bool,
    rules: Vec<Rule>,
}

/// Where a socket has sent something, and when.
#[derive(Default)]
pub struct Asked(Vec<(SocketAddr, u64)>);

impl Asked {
    pub fn note(&mut self, to: SocketAddr) {
        let now = ticks();
        self.0.retain(|(address, _)| *address != to);
        if self.0.len() >= MOST_ASKED {
            self.0.remove(0);
        }
        self.0.push((to, now));
    }

    fn expects(&self, from: SocketAddr) -> bool {
        let now = ticks();
        self.0.iter().any(|&(to, when)| {
            let is_for_all = match to.ip() {
                // Any address can be that of the broadcasts of its network.
                IpAddr::V4(ip) => ip.is_multicast() || ip.octets()[3] == 255,
                IpAddr::V6(ip) => ip.is_multicast(),
            };
            match is_for_all {
                true => now < when + GROUP_ANSWER_TIME && to.port() == from.port(),
                false => now < when + ANSWER_TIME && to == from,
            }
        })
    }
}

fn text(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&units[..end]).ok()
}

impl Rule {
    fn new(given: FirewallRule) -> Result<Self> {
        let name = text(&given.name).filter(|name| !name.is_empty());
        let program = text(&given.program);
        let (Some(_), Some(program)) = (name, program) else {
            return Err(Status::INVALID_PARAMETER);
        };
        let is_protocol = matches!(
            given.protocol,
            firewall::ANY | firewall::TCP | firewall::UDP
        );
        if !is_protocol || given.first > given.last || given.last > u16::MAX as u32 {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Self {
            given,
            program: program.to_lowercase(),
        })
    }

    fn is_about(&self, protocol: u32, port: u16, program: &str) -> bool {
        let given = &self.given;
        given.is_off == 0
            && (given.protocol == firewall::ANY || given.protocol == protocol)
            && (given.first..=given.last).contains(&(port as u32))
            && (self.program.is_empty() || self.program == program.to_lowercase())
    }
}

impl Firewall {
    pub fn new() -> Self {
        Self {
            is_on: true,
            rules: Vec::new(),
        }
    }

    /// Whether there is a rule that lets it through. Those that block count for more.
    fn allows(&self, protocol: u32, entry: &Entry) -> bool {
        let is_about = |rule: &&Rule| rule.is_about(protocol, entry.port, &entry.program);
        let mut about = self.rules.iter().filter(is_about).peekable();
        about.peek().is_some() && about.all(|rule| rule.given.blocks == 0)
    }

    /// Can someone from outside connect to it?
    pub(super) fn lets_connect(&self, entry: &Entry) -> bool {
        !self.is_on || self.allows(firewall::TCP, entry)
    }

    /// Can that datagram from outside reach it?
    pub(super) fn lets_datagram(&self, entry: &Entry, from: SocketAddr) -> bool {
        !self.is_on || entry.asked.expects(from) || self.allows(firewall::UDP, entry)
    }

    pub fn add(&mut self, rule: FirewallRule) -> Result {
        let rule = Rule::new(rule)?;
        if self.rules.len() >= MOST_RULES {
            return Err(Status::NO_MEMORY);
        }
        self.rules.push(rule);
        Ok(())
    }

    /// Those with that name, or all of them. Returns how many there were.
    fn remove(&mut self, name: Option<&str>) -> usize {
        let before = self.rules.len();
        let name = name.map(str::to_lowercase);
        self.rules.retain(|rule| {
            let own = text(&rule.given.name).unwrap_or_default();
            name.as_ref()
                .is_some_and(|name| *name != own.to_lowercase())
        });
        before - self.rules.len()
    }

    fn write(&self) -> Vec<u32> {
        let mut numbers = alloc::vec![VERSION, self.is_on as u32];
        for rule in &self.rules {
            // SAFETY: it is made only of numbers, without gaps, and it is aligned for them.
            let words: &[u32; RULE_WORDS] = unsafe { &*(&raw const rule.given).cast() };
            numbers.extend(words);
        }
        numbers
    }

    /// If it is not understood, it is as if there was nothing: on and without rules.
    fn read(numbers: &[u32]) -> Self {
        let mut found = Self::new();
        let [VERSION, is_on, rules @ ..] = numbers else {
            return found;
        };
        let (rules, []) = rules.as_chunks::<RULE_WORDS>() else {
            return found;
        };
        for words in rules {
            // SAFETY: any numbers are valid for it, and they are as many.
            let rule = unsafe { words.as_ptr().cast::<FirewallRule>().read_unaligned() };
            if found.add(rule).is_err() {
                return Self::new();
            }
        }
        found.is_on = *is_on != 0;
        found
    }
}

/// What was chosen the last time.
pub fn restore() {
    let found = kept::read(NAME).map(|numbers| Firewall::read(&numbers));
    if let (Some(found), Some(stack)) = (found, &mut *STACK.lock()) {
        stack.firewall = found;
    }
}

pub fn state() -> Result<FirewallState> {
    let stack = STACK.lock();
    let firewall = &stack.as_ref().ok_or(Status::NETWORK_UNREACHABLE)?.firewall;
    Ok(FirewallState {
        is_on: firewall.is_on as u32,
        count: firewall.rules.len() as u32,
    })
}

pub fn rules() -> Result<Vec<FirewallRule>> {
    let stack = STACK.lock();
    let firewall = &stack.as_ref().ok_or(Status::NETWORK_UNREACHABLE)?.firewall;
    Ok(firewall.rules.iter().map(|rule| rule.given).collect())
}

/// Changes something and keeps it. If it cannot be kept, it is valid until the machine is turned
/// off, and whoever asked for it finds out.
fn change<T>(action: impl FnOnce(&mut Firewall) -> Result<T>) -> Result<T> {
    let (done, numbers) = {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let done = action(&mut stack.firewall)?;
        (done, stack.firewall.write())
    };
    kept::write(NAME, &numbers)?;
    Ok(done)
}

pub fn switch(is_on: bool) -> Result {
    change(|firewall| {
        firewall.is_on = is_on;
        Ok(())
    })
}

pub fn add(rule: FirewallRule) -> Result {
    change(|firewall| firewall.add(rule))
}

/// Without a name, all of them.
pub fn remove(name: &[u16]) -> Result<usize> {
    let name = text(name).ok_or(Status::INVALID_PARAMETER)?;
    change(|firewall| {
        let name = Some(name.as_str()).filter(|name| !name.is_empty());
        Ok(firewall.remove(name))
    })
}

/// As at the beginning.
pub fn reset() -> Result {
    change(|firewall| {
        *firewall = Firewall::new();
        Ok(())
    })
}

/// That what is kept is what is read, and that anything broken closes it.
pub fn check_kept() {
    let mut firewall = Firewall::new();
    firewall.is_on = false;
    let rule = FirewallRule::new("uno", r"C:\Uno.exe", firewall::TCP, 80, 90);
    firewall.add(rule).unwrap();
    let numbers = firewall.write();
    let read = Firewall::read(&numbers);
    assert!(!read.is_on && read.rules.len() == 1 && read.write() == numbers);
    assert!(read.rules[0].is_about(firewall::TCP, 85, r"c:\uno.EXE"));
    assert!(!read.rules[0].is_about(firewall::UDP, 85, r"c:\uno.exe"));
    assert!(!read.rules[0].is_about(firewall::TCP, 91, r"c:\uno.exe"));
    assert!(!read.rules[0].is_about(firewall::TCP, 85, r"c:\dos.exe"));
    let broken = Firewall::read(&numbers[..numbers.len() - 1]);
    assert!(broken.is_on && broken.rules.is_empty());
}
