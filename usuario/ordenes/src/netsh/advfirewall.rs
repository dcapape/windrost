//! `netsh advfirewall`: the firewall, with the words of the Windows one.

use crate::{Values, word};
use comun::firewall::{
    BLOCKS, DOMAIN, ENABLED, EVERYWHERE, OUTBOUND, PRIVATE, PROFILES, PUBLIC, Profile, Rule,
    applies_in,
};
use ordenes::firewall::{self, Rules, set_name, set_program, text, written};
use ordenes::{Result, failure, folders, say};

const USAGE: &str = r#"Cambia el firewall.

  netsh advfirewall show allprofiles|currentprofile|domainprofile|privateprofile|publicprofile
      [state|firewallpolicy]
  netsh advfirewall show blocked
  netsh advfirewall set allprofiles|currentprofile|… state on|off
  netsh advfirewall set allprofiles|currentprofile|… firewallpolicy
      blockinbound|allowinbound,blockoutbound|allowoutbound
  netsh advfirewall reset

  netsh advfirewall firewall show rule name=all|"Nombre" [dir=in|out]
  netsh advfirewall firewall add rule name="Nombre" dir=in|out action=allow|block
      [program="C:\carpeta\programa.exe"] [protocol=any|tcp|udp|icmpv4|icmpv6|número]
      [localport=80,5000-5010] [remoteport=…] [remoteip=any|localsubnet|10.0.0.0/24,…]
      [profile=any|domain,private,public] [enable=yes|no]
  netsh advfirewall firewall set rule name="Nombre" [dir=in|out] new enable=yes|no [action=…] …
  netsh advfirewall firewall delete rule name=all|"Nombre" [dir=in|out] [program=…]
      [profile=…] [protocol=…] [localport=…] [remoteport=…]"#;

fn wrong() -> ordenes::Failure {
    failure(1, USAGE)
}

/// The flags of the kinds of network, separated by commas.
fn read_profiles(text: &str) -> Result<u32> {
    let text = text.to_lowercase();
    if text.trim() == "any" {
        return Ok(EVERYWHERE);
    }
    let one = |name: &str| match name.trim() {
        "domain" => Ok(applies_in(DOMAIN)),
        "private" => Ok(applies_in(PRIVATE)),
        "public" => Ok(applies_in(PUBLIC)),
        _ => Err(failure(
            1,
            "Uno o varios de los perfiles no valen: son any, o domain, private y public.",
        )),
    };
    text.split(',')
        .try_fold(0, |all, name| Ok(all | one(name)?))
}

/// `Privada,Pública`.
fn write_profiles(rule: &Rule) -> String {
    let all = [
        (DOMAIN, "Dominio"),
        (PRIVATE, "Privada"),
        (PUBLIC, "Pública"),
    ];
    let all = all.iter().filter(|one| rule.is(applies_in(one.0)));
    all.map(|one| one.1).collect::<Vec<_>>().join(",")
}

/// What the typed values say, `name=value`, on top of a rule.
fn apply(rule: &mut Rule, values: &[String]) -> Result {
    let flag = |rule: &mut Rule, flag: u32, value: &str, set: &str, unset: &str| {
        match value.to_lowercase() {
            value if value == set => rule.flags |= flag,
            value if value == unset => rule.flags &= !flag,
            _ => {
                return Err(failure(
                    1,
                    format!("«{value}» no vale: tiene que ser {set} o {unset}."),
                ));
            }
        }
        Ok(())
    };
    // The ports depend on the protocol, wherever it is.
    let is_protocol = |value: &&String| value.to_lowercase().starts_with("protocol=");
    let (first, rest): (Vec<_>, Vec<_>) = values.iter().partition(is_protocol);
    for typed in first.into_iter().chain(rest) {
        let (name, value) = typed.split_once('=').ok_or_else(wrong)?;
        match name.to_lowercase().as_str() {
            "name" => set_name(rule, value)?,
            "dir" => flag(rule, OUTBOUND, value, "out", "in")?,
            "action" => flag(rule, BLOCKS, value, "block", "allow")?,
            "enable" => flag(rule, ENABLED, value, "yes", "no")?,
            "program" => set_program(rule, value)?,
            "protocol" => {
                rule.protocol = text::read_protocol(value)?;
                if !Rule::has_ports(rule.protocol) {
                    rule.local_ports = Rule::EMPTY.local_ports;
                    rule.remote_ports = Rule::EMPTY.remote_ports;
                }
            }
            "localport" => rule.local_ports = text::read_ports(value)?,
            "remoteport" => rule.remote_ports = text::read_ports(value)?,
            "remoteip" => rule.remotes = text::read_networks(value)?,
            "profile" => rule.flags = rule.flags & !EVERYWHERE | read_profiles(value)?,
            // They change nothing here.
            "description" | "edge" => {}
            "localip" | "interfacetype" if value.eq_ignore_ascii_case("any") => {}
            "security" if value.eq_ignore_ascii_case("notrequired") => {}
            _ => {
                return Err(failure(
                    1,
                    format!("windrost no admite «{typed}» en una regla."),
                ));
            }
        }
    }
    let ports = [rule.local_ports, rule.remote_ports];
    let has_any = ports.as_flattened().iter().any(|one| !one.is_unused());
    if has_any && !Rule::has_ports(rule.protocol) {
        return Err(failure(
            1,
            "Los puertos necesitan protocol=tcp o protocol=udp.",
        ));
    }
    Ok(())
}

/// Is it one of those that the values describe? Whatever they do not mention does not matter.
fn is_described(rule: &Rule, values: &[String]) -> Result<bool> {
    let mut other = *rule;
    for typed in values {
        let (name, value) = typed.split_once('=').ok_or_else(wrong)?;
        match name.to_lowercase().as_str() {
            "name" if value.eq_ignore_ascii_case("all") => {}
            "name" => {
                let same = written(&rule.name).to_lowercase() == value.trim().to_lowercase();
                if !same {
                    return Ok(false);
                }
            }
            "verbose" => {}
            "program" => {
                set_program(&mut other, value)?;
                let lower = |rule: &Rule| written(&rule.program).to_lowercase();
                if lower(rule) != lower(&other) {
                    return Ok(false);
                }
            }
            "dir" | "protocol" | "localport" | "remoteport" | "remoteip" | "profile" => {
                other = *rule;
                // Whether they go together is known by the rule itself.
                match name.to_lowercase().as_str() {
                    "localport" => other.local_ports = text::read_ports(value)?,
                    "remoteport" => other.remote_ports = text::read_ports(value)?,
                    _ => apply(&mut other, std::slice::from_ref(typed))?,
                }
                if other != *rule {
                    return Ok(false);
                }
            }
            _ => return Err(wrong()),
        }
    }
    Ok(true)
}

fn need_name(values: &[String]) -> Result {
    let is_name = |value: &String| value.to_lowercase().starts_with("name=");
    match values.iter().any(is_name) {
        true => Ok(()),
        false => Err(wrong()),
    }
}

fn no_match<T>() -> Result<T> {
    Err(failure(
        1,
        "Ninguna regla coincide con lo que se ha pedido.",
    ))
}

fn show_rule(rule: &Rule) {
    let line = |name: &str, value: &str| say!("{name:<38}{value}");
    say!("");
    line("Nombre de regla:", &written(&rule.name));
    say!("{}", "-".repeat(70));
    line("Habilitada:", text::yes_or_no(rule.is(ENABLED)));
    line(
        "Dirección:",
        if rule.is(OUTBOUND) {
            "Salida"
        } else {
            "Entrada"
        },
    );
    line("Perfiles:", &write_profiles(rule));
    let program = written(&rule.program);
    line(
        "Programa:",
        if program.is_empty() {
            "Cualquiera"
        } else {
            &program
        },
    );
    line("Protocolo:", &text::protocol(rule.protocol));
    if Rule::has_ports(rule.protocol) {
        line("Puerto local:", &text::ports(&rule.local_ports));
        line("Puerto remoto:", &text::ports(&rule.remote_ports));
    }
    line("Dirección remota:", &text::networks(&rule.remotes));
    line(
        "Acción:",
        if rule.is(BLOCKS) {
            "Bloquear"
        } else {
            "Permitir"
        },
    );
}

fn rules(order: &str, values: &[String]) -> Result {
    match order {
        "show" => {
            need_name(values)?;
            let found = firewall::load()?.all;
            let mut count = 0;
            for rule in &found {
                if is_described(rule, values)? {
                    show_rule(rule);
                    count += 1;
                }
            }
            if count == 0 {
                return no_match();
            }
            say!("");
            return Ok(());
        }
        "add" => {
            for name in ["name=", "dir=", "action="] {
                if !values
                    .iter()
                    .any(|one| one.to_lowercase().starts_with(name))
                {
                    return Err(wrong());
                }
            }
            let mut rule = Rule::EMPTY;
            apply(&mut rule, values)?;
            firewall::change(|rules| {
                rules.all.push(rule);
                Ok(())
            })?;
        }
        "delete" => {
            need_name(values)?;
            let count = firewall::change(|rules| {
                let before = rules.all.len();
                let mut left = Vec::new();
                for rule in &rules.all {
                    if !is_described(rule, values)? {
                        left.push(*rule);
                    }
                }
                rules.all = left;
                match before - rules.all.len() {
                    0 => no_match(),
                    count => Ok(count),
                }
            })?;
            say!("Reglas eliminadas: {count}.");
        }
        _ => {
            let is_new = |value: &String| value.eq_ignore_ascii_case("new");
            let at = values.iter().position(is_new).ok_or_else(wrong)?;
            let (which, new) = (&values[..at], &values[at + 1..]);
            need_name(which)?;
            if new.is_empty() {
                return Err(wrong());
            }
            let count = firewall::change(|rules| {
                let mut count = 0;
                for rule in &mut rules.all {
                    if is_described(rule, which)? {
                        apply(rule, new)?;
                        count += 1;
                    }
                }
                match count {
                    0 => no_match(),
                    count => Ok(count),
                }
            })?;
            say!("Reglas actualizadas: {count}.");
        }
    }
    say!("Aceptar");
    Ok(())
}

/// `what`: only that part of it, or nothing for all of it.
fn show_profile(rules: &Rules, at: usize, what: Option<&str>) {
    let Profile {
        is_off,
        blocks_inbound,
        blocks_outbound,
    } = rules.policy.profiles[at];
    let name = ["de dominio", "privado", "público"][at];
    let line = |name: &str, value: &str| say!("{name:<38}{value}");
    let outcome = |blocks| if blocks != 0 { "Bloquear" } else { "Permitir" };
    let mine = rules.all.iter().filter(|rule| rule.is(applies_in(at)));
    let used = mine.clone().filter(|rule| rule.is(ENABLED)).count();
    say!("");
    say!("Configuración de Perfil {name}:");
    say!("{}", "-".repeat(70));
    if what != Some("firewallpolicy") {
        line(
            "Estado",
            if is_off == 0 {
                "Activado"
            } else {
                "Desactivado"
            },
        );
    }
    if what != Some("state") {
        line("Entrada sin ninguna regla", outcome(blocks_inbound));
        line("Salida sin ninguna regla", outcome(blocks_outbound));
    }
    if what.is_none() {
        line("Reglas", &format!("{} ({used} habilitadas)", mine.count()));
    }
}

fn show_blocked() -> Result {
    let all = firewall::blocked()?;
    if all.is_empty() {
        say!("Desde que se encendió el equipo no se ha bloqueado nada.");
    }
    for one in all {
        let program = written(&one.program);
        say!(
            "{}  {}  {:<7} {} {} puerto {}  {}  (veces: {})",
            folders::date(one.when as u64),
            if one.flags & OUTBOUND == 0 {
                "Entrada"
            } else {
                "Salida "
            },
            text::protocol(one.protocol),
            if one.flags & OUTBOUND == 0 { "de" } else { "a" },
            one.peer.ip(),
            if one.flags & OUTBOUND == 0 {
                one.local.port
            } else {
                one.peer.port
            },
            if program.is_empty() {
                "Sistema"
            } else {
                &program
            },
            one.count
        );
    }
    Ok(())
}

fn set_policy(chosen: &[usize], values: &Values) -> Result {
    let value = values.need(2, &[])?.to_lowercase();
    let what = values.need(1, &[])?.to_lowercase();
    let mut policy = Profile::INITIAL;
    match (what.as_str(), value.as_str()) {
        ("state", "on" | "off") => {}
        ("firewallpolicy", both) => {
            let (inbound, outbound) = both.split_once(',').ok_or_else(wrong)?;
            policy.blocks_inbound = match inbound {
                "blockinbound" => 1,
                "allowinbound" => 0,
                _ => return Err(wrong()),
            };
            policy.blocks_outbound = match outbound {
                "blockoutbound" => 1,
                "allowoutbound" => 0,
                _ => return Err(wrong()),
            };
        }
        _ => return Err(wrong()),
    }
    firewall::change(|rules| {
        for &at in chosen {
            let profile = &mut rules.policy.profiles[at];
            if what == "state" {
                profile.is_off = (value == "off").into();
            } else {
                profile.blocks_inbound = policy.blocks_inbound;
                profile.blocks_outbound = policy.blocks_outbound;
            }
        }
        Ok(())
    })?;
    say!("Aceptar");
    Ok(())
}

/// The places of the kinds of network that are named.
fn profiles(name: Option<&String>) -> Result<Vec<usize>> {
    Ok(match name.ok_or_else(wrong)?.to_lowercase().as_str() {
        "allprofiles" => (0..PROFILES).collect(),
        "currentprofile" => vec![firewall::current_profile()?],
        "domainprofile" => vec![DOMAIN],
        "privateprofile" => vec![PRIVATE],
        "publicprofile" => vec![PUBLIC],
        _ => return Err(wrong()),
    })
}

pub fn run(arguments: &[String]) -> Result {
    let order = arguments.first().map(|word| word.to_lowercase());
    let rest = arguments.get(1..).unwrap_or_default();
    match order.as_deref() {
        None | Some("/?" | "-?" | "?" | "help") => {
            say!("{USAGE}");
            Ok(())
        }
        Some("firewall") => {
            let order = word(rest.first(), &["show", "set", "add", "delete"])?;
            match rest.get(1) {
                Some(what) if what.eq_ignore_ascii_case("rule") => rules(order, &rest[2..]),
                _ => Err(wrong()),
            }
        }
        Some("show")
            if rest
                .first()
                .is_some_and(|one| one.eq_ignore_ascii_case("blocked")) =>
        {
            show_blocked()
        }
        Some("show") => {
            let chosen = profiles(rest.first())?;
            let what = rest.get(1).map(|what| what.to_lowercase());
            if !matches!(what.as_deref(), None | Some("state" | "firewallpolicy")) {
                return Err(wrong());
            }
            let rules = firewall::load()?;
            for at in chosen {
                show_profile(&rules, at, what.as_deref());
            }
            say!("");
            Ok(())
        }
        Some("set") => set_policy(&profiles(rest.first())?, &Values { all: rest }),
        Some("reset") if rest.is_empty() => {
            firewall::change(|rules| {
                rules.reset();
                Ok(())
            })?;
            say!("Aceptar");
            Ok(())
        }
        _ => Err(wrong()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.into()).collect()
    }

    fn rule(texts: &[&str]) -> Option<Rule> {
        let mut rule = Rule::EMPTY;
        let done = apply(&mut rule, &list(texts));
        done.ok().map(|()| rule)
    }

    #[test]
    fn new_rules() {
        // The ports, before their protocol, as many installers write them.
        let web = rule(&[
            "name=Web",
            "dir=in",
            "action=allow",
            "localport=80,443",
            "protocol=TCP",
            r#"program="C:\web\web.exe""#,
            "profile=private,public",
        ]);
        let web = web.unwrap();
        assert!(web.is_valid());
        assert_eq!(
            web.flags,
            ENABLED | applies_in(PRIVATE) | applies_in(PUBLIC)
        );
        assert_eq!(write_profiles(&web), "Privada,Pública");
        assert_eq!(written(&web.program), r"C:\web\web.exe");
        assert_eq!(text::ports(&web.local_ports), "80, 443");
        for bad in [
            &["name=Web", "localport=80"][..],
            &["name="],
            &["name=Web", "program=web.exe"],
            &["name=Web", "dir=both"],
            &["name=Web", "profile=home"],
            &["name=Web", "profile=any,public"],
            &["name=Web", "profile="],
            &["name=Web", "security=authenticate"],
            &["Web"],
        ] {
            assert!(rule(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn which_rules() {
        let web = rule(&[
            "name=Web",
            "protocol=tcp",
            "localport=80",
            r"program=C:\Web.exe",
        ]);
        let web = web.unwrap();
        let is = |texts: &[&str]| is_described(&web, &list(texts)).ok();
        assert_eq!(is(&["name=all"]), Some(true));
        assert_eq!(is(&["name=web", "dir=in"]), Some(true));
        assert_eq!(is(&["name=web", "dir=out"]), Some(false));
        assert_eq!(
            is(&["name=web", "localport=80", "protocol=tcp"]),
            Some(true)
        );
        assert_eq!(is(&["name=web", "localport=81"]), Some(false));
        assert_eq!(is(&["name=web", "protocol=udp"]), Some(false));
        // They have to be the same ones, as in Windows.
        assert_eq!(is(&["name=web", "profile=any"]), Some(true));
        assert_eq!(is(&["name=web", "profile=public"]), Some(false));
        assert_eq!(is(&["name=all", r"program=c:\web.EXE"]), Some(true));
        assert_eq!(is(&["name=other"]), Some(false));
        assert_eq!(is(&["name=web", "color=red"]), None);
    }
}
