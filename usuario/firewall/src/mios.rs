//! The firewall of windrost, which belongs to its kernel.

use crate::model::{Blocked, Field, Origin, Policy, Profile, Result, Rule, Setting, System};
use comun::firewall::{
    BLOCKS, DOMAIN, ENABLED, OUTBOUND, PRIVATE, PROFILES, PUBLIC, Rule as KernelRule, applies_in,
};
use ordenes::firewall::{self, Rules, text, written};
use ordenes::{either, failure};

pub struct MiOs;

/// The names of the rules at the start, which are kept in Spanish, and how they are shown.
const NAMES: [(&str, &str); 2] = [
    ("Responder a ping (ICMPv4)", "Answer ping (ICMPv4)"),
    ("Responder a ping (ICMPv6)", "Answer ping (ICMPv6)"),
];

fn shown_name(name: String) -> String {
    let known = NAMES.iter().find(|one| one.0 == name);
    known.map_or(name, |one| either!(one.0, one.1).into())
}

/// The opposite, so that changing something else in the rule does not change its name.
fn kept_name(name: &str) -> &str {
    let known = NAMES
        .iter()
        .find(|one| either!(one.0, one.1) == name.trim());
    known.map_or(name, |one| one.0)
}

/// The bit that `Rule::profiles` has for each one, which is that of Windows.
fn bit(at: usize) -> u32 {
    1 << at
}

fn from_kernel(rule: &KernelRule) -> Rule {
    let has_ports = KernelRule::has_ports(rule.protocol);
    let ports = |all| {
        if has_ports {
            text::ports(all)
        } else {
            String::new()
        }
    };
    Rule {
        name: shown_name(written(&rule.name)),
        is_enabled: rule.is(ENABLED),
        is_outbound: rule.is(OUTBOUND),
        blocks: rule.is(BLOCKS),
        program: written(&rule.program),
        protocol: rule.protocol,
        local_ports: ports(&rule.local_ports),
        remote_ports: ports(&rule.remote_ports),
        remotes: text::networks(&rule.remotes),
        profiles: (0..PROFILES)
            .filter(|&at| rule.is(applies_in(at)))
            .map(bit)
            .sum(),
        extra: String::new(),
        group: String::new(),
        origin: Origin::MiOs(Box::new(*rule)),
    }
}

fn to_kernel(rule: &Rule) -> std::result::Result<KernelRule, (Field, String)> {
    let mut new = KernelRule::EMPTY;
    new.flags = 0;
    for (flag, value) in [
        (ENABLED, rule.is_enabled),
        (OUTBOUND, rule.is_outbound),
        (BLOCKS, rule.blocks),
    ] {
        new.flags |= if value { flag } else { 0 };
    }
    for at in (0..PROFILES).filter(|&at| rule.profiles & bit(at) != 0) {
        new.flags |= applies_in(at);
    }
    if rule.profiles == 0 {
        let why = either!(
            "Elige al menos una clase de red.",
            "Choose at least one kind of network."
        );
        return Err((Field::Profiles, why.into()));
    }
    firewall::set_name(&mut new, kept_name(&rule.name))
        .map_err(|error| (Field::Name, error.text))?;
    firewall::set_program(&mut new, &rule.program).map_err(|error| (Field::Program, error.text))?;
    new.protocol = rule.protocol;
    if KernelRule::has_ports(rule.protocol) {
        new.local_ports =
            text::read_ports(&rule.local_ports).map_err(|error| (Field::LocalPorts, error))?;
        new.remote_ports =
            text::read_ports(&rule.remote_ports).map_err(|error| (Field::RemotePorts, error))?;
    }
    new.remotes = text::read_networks(&rule.remotes).map_err(|error| (Field::Remotes, error))?;
    Ok(new)
}

/// The one of the kernel. It has already been checked.
fn kernel_rule(rule: &Rule) -> ordenes::Result<KernelRule> {
    to_kernel(rule).map_err(|(_, why)| failure(1, why))
}

/// Where a rule is now.
fn find(rules: &Rules, rule: &Rule) -> ordenes::Result<usize> {
    let at = match &rule.origin {
        Origin::MiOs(old) => rules.all.iter().position(|one| *one == **old),
        _ => None,
    };
    at.ok_or_else(|| {
        failure(
            1,
            either!(
                "Otro programa acaba de cambiar o eliminar esa regla.",
                "Another program has just changed or deleted that rule."
            ),
        )
    })
}

fn change(edit: impl FnMut(&mut Rules) -> ordenes::Result) -> Result {
    firewall::change(edit).map_err(|error| error.text)
}

impl System for MiOs {
    fn policy(&self) -> Result<Policy> {
        let policy = firewall::load().map_err(|error| error.text)?.policy;
        let current = firewall::current_profile().map_err(|error| error.text)?;
        let names = [
            (DOMAIN, either!("Dominio", "Domain")),
            (PRIVATE, either!("Privada", "Private")),
            (PUBLIC, either!("Pública", "Public")),
        ];
        let profiles = names.map(|(at, name)| {
            let profile = &policy.profiles[at];
            Profile {
                name,
                bit: bit(at),
                is_in_use: at == current,
                is_on: profile.is_off == 0,
                blocks_inbound: profile.blocks_inbound != 0,
                blocks_outbound: profile.blocks_outbound != 0,
                blocks_everything: false,
            }
        });
        Ok(Policy {
            profiles: profiles.into(),
            has_groups: false,
            warning: "",
        })
    }

    fn rules(&self) -> Result<Vec<Rule>> {
        let rules = firewall::load().map_err(|error| error.text)?;
        Ok(rules.all.iter().map(from_kernel).collect())
    }

    fn blocked(&self) -> Result<Vec<Blocked>> {
        let all = firewall::blocked().map_err(|error| error.text)?;
        let blocked = all.iter().map(|one| Blocked {
            when: one.when as u64,
            count: one.count,
            is_outbound: one.flags & OUTBOUND != 0,
            protocol: one.protocol,
            local_port: one.local.port,
            peer: one.peer.ip(),
            peer_port: one.peer.port,
            program: written(&one.program),
        });
        Ok(blocked.collect())
    }

    fn can_change(&self) -> bool {
        crate::windows::is_administrator()
    }

    fn is_quick(&self) -> bool {
        true
    }

    fn check(&self, rule: &Rule) -> std::result::Result<Rule, (Field, String)> {
        let new = from_kernel(&to_kernel(rule)?);
        Ok(Rule {
            origin: rule.origin.clone(),
            ..new
        })
    }

    fn set(&self, chosen: u32, setting: Setting, value: bool) -> Result {
        change(|rules| {
            for at in (0..PROFILES).filter(|&at| chosen & bit(at) != 0) {
                let profile = &mut rules.policy.profiles[at];
                match setting {
                    Setting::IsOn => profile.is_off = (!value).into(),
                    Setting::BlocksInbound => profile.blocks_inbound = value.into(),
                    Setting::BlocksOutbound => profile.blocks_outbound = value.into(),
                }
            }
            Ok(())
        })
    }

    fn add(&self, rule: &Rule) -> Result {
        change(|rules| {
            rules.all.push(kernel_rule(rule)?);
            Ok(())
        })
    }

    fn replace(&self, changes: &[(Rule, Rule)]) -> Result {
        change(|rules| {
            for (old, new) in changes {
                let at = find(rules, old)?;
                rules.all[at] = kernel_rule(new)?;
            }
            Ok(())
        })
    }

    fn remove(&self, gone: &[Rule]) -> Result {
        change(|rules| {
            for rule in gone {
                // If it is no longer there, better.
                if let Ok(at) = find(rules, rule) {
                    rules.all.remove(at);
                }
            }
            Ok(())
        })
    }

    fn reset(&self) -> Result {
        change(|rules| {
            rules.reset();
            Ok(())
        })
    }
}
