//! `netsh advfirewall`: who can start talking to the programs from outside. Only what comes in can
//! be chosen: what goes out is never blocked.

use super::word;
use comun::nt::{FirewallRule, FirewallState, Status, firewall};
use ordenes::network::function;
use ordenes::{Result, failure, say};
use std::env;

pub const USAGE: &str = r#"Cambia el cortafuegos.

  netsh advfirewall show allprofiles
  netsh advfirewall set allprofiles state on|off
  netsh advfirewall reset
  netsh advfirewall firewall show rule name=all|"Nombre"
  netsh advfirewall firewall add rule name="Nombre" dir=in action=allow|block
      [program="C:\ruta\programa.exe"] [protocol=tcp|udp|any]
      [localport=80|80,443|5000-5010|any] [enable=yes|no]
  netsh advfirewall firewall delete rule name=all|"Nombre""#;

fn wrong() -> ordenes::Failure {
    failure(1, USAGE)
}

/// Asks the kernel for something.
fn control(operation: u32, a: u64, b: u64) -> Result {
    type Control = extern "system" fn(u32, u64, u64) -> Status;
    let control = function(c"ntdll.dll", c"NtControlFirewall")?;
    // SAFETY: it is the signature that `ntdll.dll` gives it, and the callers give valid pointers.
    let control: Control = unsafe { std::mem::transmute(control) };
    match control(operation, a, b) {
        Status::SUCCESS => Ok(()),
        Status::ACCESS_DENIED => Err(failure(
            1,
            "La operación solicitada requiere elevación (ejecutar como administrador).",
        )),
        Status::NO_MEMORY => Err(failure(1, "Ya hay demasiadas reglas.")),
        status => Err(failure(1, format!("Error {:#x}.", status.0))),
    }
}

fn state() -> Result<FirewallState> {
    let mut state = FirewallState::default();
    control(firewall::STATE, &raw mut state as u64, 0)?;
    Ok(state)
}

fn rules() -> Result<Vec<FirewallRule>> {
    let count = state()?.count as usize;
    let mut rules = vec![FirewallRule::new("", "", 0, 0, 0); count];
    control(firewall::LIST, rules.as_mut_ptr() as u64, count as u64)?;
    // Someone may have deleted some in the meantime.
    rules.retain(|rule| rule.name[0] != 0);
    Ok(rules)
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// Everything here has a name: `name=value`.
fn values(arguments: &[String]) -> Result<Vec<(String, &str)>> {
    if !arguments.iter().all(|argument| argument.contains('=')) {
        return Err(wrong());
    }
    let pairs = arguments.iter().filter_map(|one| one.split_once('='));
    Ok(pairs
        .map(|(name, value)| (name.to_lowercase(), value))
        .collect())
}

fn ports(text: &str) -> Result<Vec<(u16, u16)>> {
    if text.eq_ignore_ascii_case("any") {
        return Ok(vec![(0, u16::MAX)]);
    }
    let port = |text: &str| text.trim().parse::<u16>().ok();
    let range = |part: &str| match part.split_once('-') {
        Some((first, last)) => Some((port(first)?, port(last)?)).filter(|(a, b)| a <= b),
        None => port(part).map(|port| (port, port)),
    };
    let all: Option<Vec<_>> = text.split(',').map(range).collect();
    all.ok_or_else(|| failure(1, format!("«{text}» no son puertos válidos.")))
}

/// The rules that are asked for, one for each group of ports.
fn new_rules(arguments: &[String]) -> Result<Vec<FirewallRule>> {
    let (mut name, mut program, mut action, mut direction) = (None, String::new(), None, None);
    let (mut protocol, mut places, mut is_off) = (firewall::ANY, None, false);
    for (key, value) in values(arguments)? {
        let low = value.to_lowercase();
        match (key.as_str(), low.as_str()) {
            ("name", "" | "all") => return Err(failure(1, "Ese nombre no se puede usar.")),
            ("name", _) => name = Some(value),
            ("program", "any") => {}
            ("program", _) => program = expand(value),
            ("action", "allow") => action = Some(false),
            ("action", "block") => action = Some(true),
            ("dir", "in") => direction = Some(()),
            ("dir", "out") => {
                let text =
                    "El cortafuegos de mi-os solo mira lo que entra: no hay reglas de salida.";
                return Err(failure(1, text));
            }
            ("protocol", "any") => protocol = firewall::ANY,
            ("protocol", "tcp" | "6") => protocol = firewall::TCP,
            ("protocol", "udp" | "17") => protocol = firewall::UDP,
            ("localport", _) => places = Some(ports(value)?),
            ("enable", "yes") => is_off = false,
            ("enable", "no") => is_off = true,
            ("description", _) | ("profile" | "remoteip" | "localip" | "remoteport", "any") => {}
            // Ignoring it would let in more than what is wanted.
            _ => {
                let text = format!("mi-os no admite «{key}={value}» en las reglas.");
                return Err(failure(1, text));
            }
        }
    }
    let (Some(name), Some(blocks), Some(())) = (name, action, direction) else {
        return Err(wrong());
    };
    if name.encode_utf16().count() > 63 || program.encode_utf16().count() > 259 {
        return Err(failure(1, "El nombre o la ruta son demasiado largos."));
    }
    if !program.is_empty() && program.as_bytes().get(1) != Some(&b':') {
        return Err(failure(1, "La ruta del programa tiene que ser completa."));
    }
    if places.is_some() && protocol == firewall::ANY {
        return Err(failure(
            1,
            "Para elegir puertos hace falta protocol=tcp o udp.",
        ));
    }
    let places = places.unwrap_or(vec![(0, u16::MAX)]);
    let new = |(first, last)| FirewallRule {
        blocks: blocks as u32,
        is_off: is_off as u32,
        ..FirewallRule::new(name, &program, protocol, first, last)
    };
    Ok(places.into_iter().map(new).collect())
}

/// The variables of a path, such as `%ProgramFiles%`.
fn expand(path: &str) -> String {
    let mut parts = path.split('%');
    let mut whole = parts.next().unwrap_or_default().to_string();
    while let Some(name) = parts.next() {
        match (env::var(name), parts.next()) {
            (Ok(value), Some(rest)) => whole += &(value + rest),
            (_, Some(rest)) => whole += &format!("%{name}%{rest}"),
            (_, None) => whole += &format!("%{name}"),
        }
    }
    whole
}

fn show_rules(wanted: &str) -> Result {
    let is_wanted = |rule: &&FirewallRule| {
        wanted.eq_ignore_ascii_case("all")
            || text(&rule.name).to_lowercase() == wanted.to_lowercase()
    };
    let all = rules()?;
    let found: Vec<_> = all.iter().filter(is_wanted).collect();
    if found.is_empty() {
        return Err(failure(
            1,
            "Ninguna regla coincide con los criterios especificados.",
        ));
    }
    for rule in found {
        let program = Some(text(&rule.program)).filter(|program| !program.is_empty());
        let ports = match (rule.first, rule.last) {
            (0, 65535) => "Cualquiera".into(),
            (first, last) if first == last => first.to_string(),
            (first, last) => format!("{first}-{last}"),
        };
        let protocol = match rule.protocol {
            firewall::TCP => "TCP",
            firewall::UDP => "UDP",
            _ => "Cualquiera",
        };
        let yes = |is: bool| if is { "Sí" } else { "No" };
        say!("");
        say!("{:<38}{}", "Nombre de regla:", text(&rule.name));
        say!("{}", "-".repeat(70));
        say!("{:<38}{}", "Habilitada:", yes(rule.is_off == 0));
        say!("{:<38}{}", "Dirección:", "Dentro");
        say!("{:<38}{protocol}", "Protocolo:");
        say!("{:<38}{ports}", "Puerto local:");
        say!(
            "{:<38}{}",
            "Programa:",
            program.as_deref().unwrap_or("Cualquiera")
        );
        let action = if rule.blocks == 0 {
            "Permitir"
        } else {
            "Bloquear"
        };
        say!("{:<38}{action}", "Acción:");
    }
    say!("");
    Ok(())
}

/// What comes after `advfirewall firewall`.
fn change_rules(arguments: &[String]) -> Result {
    let order = word(arguments.first(), &["show", "add", "delete"], USAGE)?;
    word(arguments.get(1), &["rule"], USAGE)?;
    let rest = &arguments[2..];
    if order == "add" {
        for rule in new_rules(rest)? {
            control(firewall::ADD, &raw const rule as u64, 0)?;
        }
        say!("Aceptar\r\n");
        return Ok(());
    }
    let values = values(rest)?;
    let [(key, name)] = &values[..] else {
        return Err(wrong());
    };
    if key != "name" || name.is_empty() {
        return Err(wrong());
    }
    if order == "show" {
        return show_rules(name);
    }
    let name = if name.eq_ignore_ascii_case("all") {
        ""
    } else {
        name
    };
    let wanted = FirewallRule::new(name, "", 0, 0, 0).name;
    let mut count = 0u32;
    control(
        firewall::REMOVE,
        wanted.as_ptr() as u64,
        &raw mut count as u64,
    )?;
    if count == 0 {
        return Err(failure(
            1,
            "Ninguna regla coincide con los criterios especificados.",
        ));
    }
    say!("Se eliminaron {count} reglas.\r\nAceptar\r\n");
    Ok(())
}

pub fn run(arguments: &[String]) -> Result {
    // There is only one network, and it is the same for the three profiles of Windows.
    const PROFILES: [&str; 5] = [
        "allprofiles",
        "currentprofile",
        "domainprofile",
        "privateprofile",
        "publicprofile",
    ];
    let order = word(
        arguments.first(),
        &["firewall", "show", "set", "reset"],
        USAGE,
    )?;
    let rest = &arguments[1..];
    match order {
        "firewall" => return change_rules(rest),
        "reset" => control(firewall::RESET, 0, 0)?,
        "show" => {
            word(rest.first(), &PROFILES, USAGE)?;
            let state = state()?;
            let is_on = if state.is_on != 0 {
                "ACTIVAR"
            } else {
                "DESACTIVAR"
            };
            say!("");
            say!("{:<38}{is_on}", "Estado");
            say!(
                "{:<38}{}",
                "Directiva de firewall",
                "BlockInbound,AllowOutbound"
            );
            say!("{:<38}{}", "Reglas", state.count);
            say!("");
            return Ok(());
        }
        _ => {
            word(rest.first(), &PROFILES, USAGE)?;
            word(rest.get(1), &["state"], USAGE)?;
            let is_on = word(rest.get(2), &["on", "off"], USAGE)? == "on";
            control(firewall::SWITCH, is_on as u64, 0)?;
        }
    }
    say!("Aceptar\r\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(line: &[&str]) -> Option<Vec<FirewallRule>> {
        let line: Vec<String> = line.iter().map(|&one| one.into()).collect();
        new_rules(&line).ok()
    }

    #[test]
    fn rules() {
        let start = ["name=Web", "dir=in", "action=allow"];
        let with = |more: &[&str]| made(&[&start[..], more].concat());
        let [all] = with(&[]).unwrap()[..] else {
            panic!()
        };
        assert_eq!((all.protocol, all.first, all.last), (0, 0, 65535));
        let some = with(&["protocol=TCP", "localport=80,5000-5010"]).unwrap();
        let some: Vec<_> = some.iter().map(|rule| (rule.first, rule.last)).collect();
        assert_eq!(some, [(80, 80), (5000, 5010)]);
        for bad in [
            &["localport=80"][..],
            &["protocol=tcp", "localport=90-80"],
            &["protocol=tcp", "localport=70000"],
            &["remoteip=10.0.0.1"],
            &["program=uno.exe"],
            &["dir=out"],
            &["suelto"],
        ] {
            assert!(with(bad).is_none(), "{bad:?}");
        }
        assert!(made(&["dir=in", "action=allow"]).is_none());
        assert!(made(&["name=all", "dir=in", "action=allow"]).is_none());
    }
}
